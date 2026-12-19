//! End to end: geo-server in process, the real Python sidecar (`server/raster`), the fixture COG
//! and the fixture ward GeoParquet. The stored result is read back and its values checked.
//!
//! The second test takes its zones from a boundary registered through `/v1/boundaries`, so the
//! zone file is read from the run's S3 (RustFS) by the sidecar through pyarrow. The sidecar gets
//! the repository's shared S3 variables (`GEO_S3_ENDPOINT_URL`, `GEO_S3_REGION` and the AWS keys)
//! from this process's environment, as the workspace and `docker-compose.yml` set them.
//!
//! Ignored by default: it starts `uv run python -m geo_raster` in `server/raster` on a local port
//! and waits for its health route. Run once by hand:
//! `cargo test --manifest-path server/Cargo.toml -p geo-server --test raster_stats_e2e -- --ignored`.
mod common;

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{FileStore, Kind, NewDataset, Source};
use serde_json::json;

const PORT: u16 = 8092;
/// The boundary test's sidecar, so both tests can run at once.
const BOUNDARY_PORT: u16 = 8093;
const PUBLIC: &str = "https://geo.example.test";
/// Cells and mean rainfall per ward, computed with numpy from `testdata/rainfall_sample.tif`: each cell
/// counts when its centre lies inside the ward polygon, and nodata cells are left out. The same
/// reference is in `server/raster/tests/test_stats.py`.
const REFERENCE: &[(&str, i64, f64)] = &[
    ("KE047001", 132, 94.75227303938432),
    ("KE047002", 132, 99.60303034926906),
    ("KE047003", 132, 104.74999988440311),
    ("KE047004", 132, 109.85075736768317),
    ("KE047005", 120, 77.40166651407877),
    ("KE047006", 120, 82.24416675567628),
    ("KE047007", 120, 87.23916645050049),
    ("KE047008", 120, 92.22333329518636),
    ("KE047009", 132, 59.59166671290542),
    ("KE047010", 132, 64.63560598546809),
    ("KE047011", 132, 69.88939371975985),
    ("KE047012", 132, 75.01590925274473),
];

fn testdata(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name);
    std::fs::canonicalize(&path).unwrap_or_else(|_| panic!("testdata/{name} exists"))
}

/// The sidecar as a child process. Killed when the test ends.
struct Sidecar(Child);

impl Drop for Sidecar {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn start_sidecar(port: u16, extra_prefixes: &[&str]) -> Sidecar {
    let raster_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../raster");
    let mut allowed = testdata("").to_string_lossy().into_owned();
    for prefix in extra_prefixes {
        allowed.push(',');
        allowed.push_str(prefix);
    }
    let child = Command::new("uv")
        .args(["run", "python", "-m", "geo_raster"])
        .current_dir(&raster_dir)
        .env("GEO_RASTER_ALLOWED_PREFIXES", allowed)
        .env("GEO_RASTER_PORT", port.to_string())
        .env("GEO_RASTER_STATS_TIMEOUT_SECS", "60")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("uv starts the sidecar");
    let sidecar = Sidecar(child);
    let health = format!("http://127.0.0.1:{port}/healthz");
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        if reqwest::get(&health)
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            return sidecar;
        }
        assert!(Instant::now() < deadline, "the sidecar did not start");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn dataset(id: &str, kind: Kind, source: Source, location: String, owner: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind,
        source,
        name: id.into(),
        location,
        tiles_path: None,
        geometry_ref: None,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({}),
        provenance: json!({}),
        owner_host: owner.into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: None,
        extent: None,
        stats: None,
    }
}

#[tokio::test]
#[ignore = "starts the Python sidecar (uv run) on 127.0.0.1:8092; run by hand with -- --ignored"]
async fn ward_means_match_the_reference_and_join_to_the_zones() {
    let _sidecar = start_sidecar(PORT, &[]).await;
    let db = TestDb::new().await;

    let mut raster = dataset(
        "ds_e2e_rain",
        Kind::Raster,
        Source::Titiler,
        testdata("rainfall_sample.tif")
            .to_string_lossy()
            .into_owned(),
        "levdex",
    );
    raster.name = "Rainfall".into();
    geo_registry::insert(&db.pool, &raster).await.unwrap();

    let mut wards = dataset(
        "ds_e2e_wards",
        Kind::Vector,
        Source::Duckdb,
        testdata("nairobi_wards_sample.geoparquet")
            .to_string_lossy()
            .into_owned(),
        "levdex",
    );
    wards.name = "Wards".into();
    wards.row_count = Some(12);
    wards.schema = json!({"columns": [
        {"name": "pcode", "type": "VARCHAR"},
        {"name": "ward_name", "type": "VARCHAR"},
        {"name": "parent_pcode", "type": "VARCHAR"},
        {"name": "geometry", "type": "geometry"}
    ]});
    geo_registry::insert(&db.pool, &wards).await.unwrap();

    let config = config_with(&[
        ("GEO_RASTER_URL", &format!("http://127.0.0.1:{PORT}")),
        ("GEO_PUBLIC_URL", PUBLIC),
    ]);
    ensure_bucket(&config, "openui-geo").await;
    let store = std::sync::Arc::new(s3_store(&config));
    let app = router_with_pool(config, db.pool.clone(), store.clone());

    let req = Request::builder()
        .method("POST")
        .uri("/v1/raster/ds_e2e_rain/stats")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"zones": "ds_e2e_wards", "stats": ["mean", "count"]}).to_string(),
        ))
        .unwrap();
    let (res, bytes) = send(&app, req).await;
    assert_eq!(
        res.status(),
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let created = json(&bytes);
    let id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["summary"]["row_count"], 12);

    // Read the stored file back. `/v1/query` reads local datasets only, so the file is copied out
    // of the managed bucket, registered as a local dataset and read through the guarded query path.
    let stored = geo_registry::get(&db.pool, &id).await.unwrap().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("stats.parquet");
    store
        .get_to_file(&stored.location, &local, 64 * 1024 * 1024)
        .await
        .unwrap_or_else(|e| panic!("cannot read the stored statistics: {e:?}"));
    let mut copy = dataset(
        "ds_e2e_stats_copy",
        Kind::Vector,
        Source::Duckdb,
        local.to_string_lossy().into_owned(),
        "levdex",
    );
    copy.schema = stored.schema.clone();
    geo_registry::insert(&db.pool, &copy).await.unwrap();
    let req = Request::builder()
        .method("POST")
        .uri("/v1/query")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "sql": "SELECT pcode, count, mean FROM ds_e2e_stats_copy ORDER BY pcode",
                "format": "json"
            })
            .to_string(),
        ))
        .unwrap();
    let (res, bytes) = send(&app, req).await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let rows: Vec<(String, i64, Option<f64>)> = json(&bytes)["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["pcode"].as_str().unwrap().to_string(),
                r["count"].as_i64().unwrap(),
                r["mean"].as_f64(),
            )
        })
        .collect();
    assert_eq!(rows.len(), REFERENCE.len());
    for ((pcode, count, mean), (code, want_count, want_mean)) in rows.iter().zip(REFERENCE) {
        assert_eq!(pcode, code);
        assert_eq!(count, want_count, "{code}");
        let got = mean.expect("a mean for every ward");
        assert!(
            (got - want_mean).abs() < 1e-6,
            "{code}: got {got}, want {want_mean}"
        );
    }

    // The result renders through its TileJSON.
    let (res, _) = send(
        &app,
        get_with_token(&format!("/v1/tiles/{id}.json"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let (res, _) = send(
        &app,
        request("DELETE", &format!("/v1/datasets/{id}"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    db.drop_db().await;
}

/// Reads a stored statistics result back through the guarded query path and checks every ward
/// against the reference. `/v1/query` reads local datasets only, so the file is copied out first.
async fn assert_matches_reference(
    app: &geo_server::app::Router,
    pool: &sqlx::PgPool,
    store: &geo_registry::S3FileStore,
    id: &str,
    code: &str,
) {
    let stored = geo_registry::get(pool, id).await.unwrap().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("stats.parquet");
    store
        .get_to_file(&stored.location, &local, 64 * 1024 * 1024)
        .await
        .unwrap_or_else(|e| panic!("cannot read the stored statistics: {e:?}"));
    let copy_id = format!("{id}_copy");
    let mut copy = dataset(
        &copy_id,
        Kind::Vector,
        Source::Duckdb,
        local.to_string_lossy().into_owned(),
        "levdex",
    );
    copy.schema = stored.schema.clone();
    geo_registry::insert(pool, &copy).await.unwrap();
    let req = Request::builder()
        .method("POST")
        .uri("/v1/query")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "sql": format!("SELECT {code}, count, mean FROM {copy_id} ORDER BY {code}"),
                "format": "json"
            })
            .to_string(),
        ))
        .unwrap();
    let (res, bytes) = send(app, req).await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let rows = json(&bytes)["rows"].as_array().unwrap().clone();
    assert_eq!(rows.len(), REFERENCE.len());
    for (row, (want_code, want_count, want_mean)) in rows.iter().zip(REFERENCE) {
        assert_eq!(row[code].as_str().unwrap(), *want_code);
        assert_eq!(row["count"].as_i64().unwrap(), *want_count, "{want_code}");
        let got = row["mean"].as_f64().expect("a mean for every ward");
        assert!(
            (got - want_mean).abs() < 1e-6,
            "{want_code}: got {got}, want {want_mean}"
        );
    }
}

#[tokio::test]
#[ignore = "starts the Python sidecar (uv run) on 127.0.0.1:8093; run by hand with -- --ignored"]
async fn boundary_zones_are_read_from_s3_by_the_sidecar() {
    let bucket = std::env::var("GEO_S3_BUCKET").expect("GEO_S3_BUCKET is set");
    let boundaries_prefix = format!("s3://{bucket}/boundaries/");
    let _sidecar = start_sidecar(BOUNDARY_PORT, &[&boundaries_prefix]).await;
    let db = TestDb::new().await;
    let scratch = tempfile::tempdir().unwrap();

    let mut raster = dataset(
        "ds_e2e_rain_b",
        Kind::Raster,
        Source::Titiler,
        testdata("rainfall_sample.tif")
            .to_string_lossy()
            .into_owned(),
        "levdex",
    );
    raster.name = "Rainfall".into();
    geo_registry::insert(&db.pool, &raster).await.unwrap();

    let config = config_with(&[
        ("GEO_DATABASE_URL", db.url.as_str()),
        (
            "GEO_RASTER_URL",
            &format!("http://127.0.0.1:{BOUNDARY_PORT}"),
        ),
        ("GEO_PUBLIC_URL", PUBLIC),
        ("GEO_ALLOWED_SOURCE_PREFIXES", &format!("s3://{bucket}/")),
        ("GEO_SCRATCH_DIR", scratch.path().to_str().unwrap()),
    ]);
    ensure_bucket(&config, &bucket).await;
    let store = std::sync::Arc::new(s3_store(&config));
    let app = router_with_pool(config, db.pool.clone(), store.clone());

    // The ward fixture, uploaded for this test, then registered as a boundary.
    let suffix = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
    let fixture_key = format!("test-fixtures/{suffix}/nairobi_wards_sample.geoparquet");
    let fixture_url = store
        .put(&fixture_key, &testdata("nairobi_wards_sample.geoparquet"))
        .await
        .unwrap();
    let boundary = format!("bnd_ke_{suffix}_adm3_2022");
    let req = Request::builder()
        .method("POST")
        .uri("/v1/boundaries")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "id": boundary, "level": "adm3", "vintage": "2022", "code_field": "pcode",
                "code_system": "pcode", "name_field": "ward_name", "unit_label": "ward",
                "source": "Test survey", "licence": "CC-BY-4.0",
                "url": fixture_url,
            })
            .to_string(),
        ))
        .unwrap();
    let (res, bytes) = send(&app, req).await;
    assert_eq!(
        res.status(),
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&bytes)
    );

    let req = Request::builder()
        .method("POST")
        .uri("/v1/raster/ds_e2e_rain_b/stats")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"zones": boundary, "stats": ["mean", "count"]}).to_string(),
        ))
        .unwrap();
    let (res, bytes) = send(&app, req).await;
    assert_eq!(
        res.status(),
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let created = json(&bytes);
    let id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["summary"]["row_count"], 12);
    assert_matches_reference(&app, &db.pool, &store, &id, "pcode").await;

    for target in [&id, &boundary] {
        let (res, _) = send(
            &app,
            request("DELETE", &format!("/v1/datasets/{target}"), "tok-levdex"),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT, "{target}");
    }
    let _ = store.remove_location(&fixture_url).await;
    db.drop_db().await;
}
