//! `POST /v1/geographies/spatial-join` end to end: real registration of a ward boundary (GDAL,
//! S3, the local geometry copy), the join through DuckDB, and the table it registers.
mod common;

use std::path::PathBuf;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::boundary::{self, BoundarySpec, NewBoundary};
use geo_registry::boundary_fetch::FetchConfig;
use geo_registry::boundary_ingest::IngestConfig;
use geo_registry::boundary_register::{Input, RegisterConfig, register};
use geo_registry::{Kind, NewDataset, S3FileStore, S3Settings, Source};
use serde_json::{Value, json};

fn testdata(name: &str) -> PathBuf {
    std::fs::canonicalize(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../testdata")
            .join(name),
    )
    .unwrap()
}

fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

fn s3() -> S3Settings {
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is set"));
    S3Settings {
        endpoint_url: Some(var("GEO_S3_ENDPOINT_URL")),
        bucket: var("GEO_S3_BUCKET"),
        region: var("GEO_S3_REGION"),
        access_key_id: var("AWS_ACCESS_KEY_ID"),
        secret_access_key: var("AWS_SECRET_ACCESS_KEY"),
    }
}

fn file_dataset(id: &str, owner: &str, kind: Kind, file: &str, crs: Option<&str>) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind,
        source: Source::Duckdb,
        name: id.into(),
        location: testdata(file).to_string_lossy().into_owned(),
        tiles_path: None,
        geometry_ref: None,
        crs_source: crs.map(str::to_string),
        schema: json!({"columns": []}),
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

fn boundary_dataset(id: &str) -> NewDataset {
    NewDataset {
        kind: Kind::Boundary,
        source: Source::Pmtiles,
        location: String::new(),
        managed: true,
        ..file_dataset(
            id,
            "levdex",
            Kind::Boundary,
            "nairobi_wards_sample.geoparquet",
            None,
        )
    }
}

fn boundary_spec(geometry: Option<String>) -> BoundarySpec {
    BoundarySpec {
        code_field: "pcode".into(),
        code_system: "pcode".into(),
        level: "adm3".into(),
        parent: None,
        parent_code_field: None,
        vintage: "2022".into(),
        name_field: Some("ward_name".into()),
        unit_label: Some("ward".into()),
        source_name: "Synthetic test set".into(),
        licence: "CC0-1.0".into(),
        min_zoom: None,
        max_zoom: None,
        repaired_count: 0,
        geometry_location: geometry,
    }
}

struct Env {
    app: geo_server::app::Router,
    db: TestDb,
    /// Ward boundary, registered for real: its ID and the copy the join reads.
    ward_boundary: String,
    _dirs: Vec<tempfile::TempDir>,
}

async fn env() -> Env {
    let db = TestDb::new().await;
    let u = unique();
    let store = S3FileStore::new(s3()).unwrap();
    let geometry = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let derived = tempfile::tempdir().unwrap();
    let cfg = RegisterConfig {
        ingest: IngestConfig {
            database_url: db.url.clone(),
            ogr2ogr: "ogr2ogr".into(),
            timeout: Duration::from_secs(300),
        },
        fetch: FetchConfig {
            allowed_prefixes: vec![],
            // A local file is registered: nothing is fetched, so no private host is needed.
            allow_private: Default::default(),
            s3: Some(s3()),
            max_bytes: 256 * 1024 * 1024,
            timeout: Duration::from_secs(60),
        },
        geometry_dir: geometry.path().to_path_buf(),
    };
    let ward_boundary = format!("bnd_ke_{u}_adm3_2022");
    register(
        &db.pool,
        &store,
        &cfg,
        NewBoundary {
            dataset: NewDataset {
                id: ward_boundary.clone(),
                ..boundary_dataset(&ward_boundary)
            },
            spec: boundary_spec(None),
        },
        Input::File(testdata("nairobi_wards_sample.geoparquet")),
        work.path(),
    )
    .await
    .unwrap();

    let stages = format!("ds_stages_{u}");
    let points = format!("ds_points_{u}");
    for d in [
        file_dataset(
            &stages,
            "levdex",
            Kind::Points,
            "stages_sample.geoparquet",
            Some("EPSG:4326"),
        ),
        file_dataset(
            &points,
            "levdex",
            Kind::Points,
            "join_points_sample.geoparquet",
            Some("EPSG:4326"),
        ),
    ] {
        geo_registry::insert(&db.pool, &d).await.unwrap();
    }
    let app = router_with_pool(
        config_with(&[
            ("GEO_QUERY_DERIVED_DIR", derived.path().to_str().unwrap()),
            (
                "GEO_BOUNDARY_GEOMETRY_DIR",
                geometry.path().to_str().unwrap(),
            ),
        ]),
        db.pool.clone(),
        std::sync::Arc::new(store),
    );
    Env {
        app,
        db,
        ward_boundary,
        _dirs: vec![geometry, work, derived],
    }
}

fn join(token: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/geographies/spatial-join")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn query(token: &str, sql: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/query")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"sql": sql, "format": "json"}).to_string(),
        ))
        .unwrap()
}

/// The table's rows, keyed by the code column.
async fn table_rows(app: &geo_server::app::Router, id: &str) -> Vec<Value> {
    let (res, body) = send(
        app,
        query("tok-levdex", &format!("SELECT * FROM {id} ORDER BY 1")),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    json(&body)["rows"].as_array().unwrap().clone()
}

#[tokio::test]
async fn stages_join_to_wards_with_counts_that_match_the_reference() {
    let e = env().await;
    let u = e
        .ward_boundary
        .trim_start_matches("bnd_ke_")
        .split('_')
        .next()
        .unwrap()
        .to_string();
    let stages = format!("ds_stages_{u}");
    let (res, body) = send(
        &e.app,
        join("tok-levdex", json!({"points": stages, "target": e.ward_boundary, "aggregates": [{"column": "registrations", "fn": "sum"}]})),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let out = json(&body);
    let summary = &out["summary"];
    assert_eq!(summary["points_total"], 500);
    assert_eq!(summary["matched"], 500);
    assert_eq!(summary["outside"], 0);
    assert_eq!(summary["areas"], 12);
    assert_eq!(summary["areas_with_points"], 12);
    assert_eq!(out["row_count"], 12);

    let reference: Value = serde_json::from_str(
        &std::fs::read_to_string(testdata("stages_wards_join_reference.json")).unwrap(),
    )
    .unwrap();
    let rows = table_rows(&e.app, out["dataset_id"].as_str().unwrap()).await;
    assert_eq!(rows.len(), 12);
    for row in rows {
        let code = row["pcode"].as_str().unwrap();
        assert_eq!(
            row["point_count"], reference["per_ward"][code],
            "ward {code}"
        );
    }
    e.db.drop_db().await;
}

/// Points registered by `s3://` URL (or uploaded) are copied to the server's query cache and joined
/// exactly as the same file on local disk is.
#[tokio::test]
async fn points_at_an_s3_location_join_the_same_as_a_local_file() {
    let e = env().await;
    let u = unique();
    let store = S3FileStore::new(s3()).unwrap();
    let key = format!("testdata/query-cache-{u}/stages.geoparquet");
    let location =
        geo_registry::FileStore::put(&store, &key, &testdata("stages_sample.geoparquet"))
            .await
            .unwrap();
    assert!(location.starts_with("s3://"), "{location}");
    let remote = format!("ds_stages_s3_{u}");
    geo_registry::insert(
        &e.db.pool,
        &NewDataset {
            location,
            ..file_dataset(
                &remote,
                "levdex",
                Kind::Points,
                "stages_sample.geoparquet",
                Some("EPSG:4326"),
            )
        },
    )
    .await
    .unwrap();
    let (res, body) = send(
        &e.app,
        join("tok-levdex", json!({"points": remote, "target": e.ward_boundary, "aggregates": [{"column": "registrations", "fn": "sum"}]})),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let summary = &json(&body)["summary"];
    assert_eq!(summary["points_total"], 500);
    assert_eq!(summary["matched"], 500);
    assert_eq!(summary["areas"], 12);
    let _ =
        geo_registry::FileStore::remove_location(&store, &format!("s3://{}/{key}", s3().bucket))
            .await;
    e.db.drop_db().await;
}

#[tokio::test]
async fn points_on_shared_edges_count_once_and_points_outside_are_reported() {
    let e = env().await;
    let u = e
        .ward_boundary
        .trim_start_matches("bnd_ke_")
        .split('_')
        .next()
        .unwrap()
        .to_string();
    let (res, body) = send(
        &e.app,
        join(
            "tok-levdex",
            json!({"points": format!("ds_points_{u}"), "target": e.ward_boundary, "aggregates": [{"column": "visits", "fn": "sum"}]}),
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let out = json(&body);
    assert_eq!(out["summary"]["points_total"], 10);
    assert_eq!(out["summary"]["matched"], 7);
    assert_eq!(out["summary"]["outside"], 3);
    assert_eq!(
        out["summary"]["matched"].as_i64().unwrap() + out["summary"]["outside"].as_i64().unwrap(),
        10
    );

    let rows = table_rows(&e.app, out["dataset_id"].as_str().unwrap()).await;
    let count = |code: &str| {
        rows.iter()
            .find(|r| r["pcode"] == code)
            .map(|r| r["point_count"].as_i64().unwrap())
            .unwrap()
    };
    // p01, p06 (on the edge with KE047002) and p08 (a corner of four wards) all land in KE047001.
    assert_eq!(count("KE047001"), 3);
    assert_eq!(count("KE047011"), 1);
    assert_eq!(count("KE047012"), 1);
    assert_eq!(
        count("KE047002"),
        0,
        "the edge point is not counted in the higher code"
    );
    // p07 sits on the edge between KE047006 and KE047007: it goes to KE047006.
    assert_eq!(count("KE047006"), 1);
    assert_eq!(count("KE047007"), 0);
    // p03 is inside KE047008 (x 36.875 to 36.95).
    assert_eq!(count("KE047008"), 1);
    let total: i64 = rows
        .iter()
        .map(|r| r["point_count"].as_i64().unwrap())
        .sum();
    assert_eq!(total, 7);
    // sum() of a BIGINT comes back as a number or a string, depending on the Arrow type.
    let v = &rows.iter().find(|r| r["pcode"] == "KE047001").unwrap()["sum_visits"];
    let sum_001: f64 = v
        .as_f64()
        .unwrap_or_else(|| v.as_str().unwrap().parse().unwrap());
    assert_eq!(sum_001, 6.0);
    e.db.drop_db().await;
}

#[tokio::test]
async fn the_output_is_a_table_keyed_by_the_boundary_code_with_geometry_ref() {
    let e = env().await;
    let u = e
        .ward_boundary
        .trim_start_matches("bnd_ke_")
        .split('_')
        .next()
        .unwrap()
        .to_string();
    let (_, body) = send(
        &e.app,
        join(
            "tok-levdex",
            json!({"points": format!("ds_points_{u}"), "target": e.ward_boundary}),
        ),
    )
    .await;
    let id = json(&body)["dataset_id"].as_str().unwrap().to_string();
    let d = geo_registry::get(&e.db.pool, &id).await.unwrap().unwrap();
    assert_eq!(d.kind, Kind::Table);
    assert_eq!(
        d.geometry_ref.unwrap(),
        json!({"boundary": e.ward_boundary, "join_key": "pcode"})
    );
    // The join key holds exactly the boundary's codes, zero-count areas included, as text.
    let key_type = d.schema["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "pcode")
        .unwrap()["type"]
        .clone();
    assert_eq!(key_type, "varchar");
    let codes = geo_registry::boundary::codes_of(&e.db.pool, &e.ward_boundary)
        .await
        .unwrap();
    let mut keys: Vec<String> = table_rows(&e.app, &id)
        .await
        .iter()
        .map(|r| r["pcode"].as_str().unwrap().to_string())
        .collect();
    keys.sort();
    assert_eq!(keys, codes);
    assert_eq!(codes.len(), 12);
    let mut conn = e.db.pool.acquire().await.unwrap();
    geo_registry::boundary::validate_join(
        &mut conn,
        &json!({"boundary": e.ward_boundary, "join_key": "pcode"}),
        d.kind,
        &d.schema,
        "levdex",
    )
    .await
    .unwrap();
    e.db.drop_db().await;
}

#[tokio::test]
async fn refusals_are_specific_and_leave_nothing_behind() {
    let e = env().await;
    let u = e
        .ward_boundary
        .trim_start_matches("bnd_ke_")
        .split('_')
        .next()
        .unwrap()
        .to_string();
    let points = format!("ds_points_{u}");
    let cases = [
        (
            json!({"points": points, "target": e.ward_boundary, "aggregates": [{"column": "x; DROP TABLE datasets", "fn": "count"}]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"points": points, "target": e.ward_boundary, "aggregates": [{"column": "visits", "fn": "median"}]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"points": points, "target": e.ward_boundary, "aggregates": [{"column": "geometry", "fn": "count"}]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"points": points, "target": "bnd_missing"}),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"points": "ds_missing", "target": e.ward_boundary}),
            StatusCode::NOT_FOUND,
        ),
    ];
    for (body, status) in cases {
        let (res, resp) = send(&e.app, join("tok-levdex", body.clone())).await;
        assert_eq!(
            res.status(),
            status,
            "{body} -> {}",
            String::from_utf8_lossy(&resp)
        );
    }
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM datasets WHERE kind = 'table'")
        .fetch_one(&e.db.pool)
        .await
        .unwrap();
    let (res, _) = send(&e.app, join("tok-levdex", json!({"points": points, "target": e.ward_boundary, "aggregates": [{"column": "nope", "fn": "count"}]}))).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM datasets WHERE kind = 'table'")
        .fetch_one(&e.db.pool)
        .await
        .unwrap();
    assert_eq!(before, after, "a refused join registers nothing");
    e.db.drop_db().await;
}

#[tokio::test]
async fn points_must_be_file_points_in_wgs84_and_another_hosts_data_is_forbidden() {
    let e = env().await;
    let u = e
        .ward_boundary
        .trim_start_matches("bnd_ke_")
        .split('_')
        .next()
        .unwrap()
        .to_string();
    let wrong_crs = format!("ds_crs_{u}");
    let polygons = format!("ds_polys_{u}");
    let theirs = format!("ds_theirs_{u}");
    for d in [
        file_dataset(
            &wrong_crs,
            "levdex",
            Kind::Points,
            "join_points_sample.geoparquet",
            Some("EPSG:3857"),
        ),
        file_dataset(
            &polygons,
            "levdex",
            Kind::Vector,
            "nairobi_wards_sample.geoparquet",
            Some("EPSG:4326"),
        ),
        file_dataset(
            &theirs,
            "other",
            Kind::Points,
            "join_points_sample.geoparquet",
            Some("EPSG:4326"),
        ),
    ] {
        geo_registry::insert(&e.db.pool, &d).await.unwrap();
    }
    let (res, _) = send(
        &e.app,
        join(
            "tok-levdex",
            json!({"points": wrong_crs, "target": e.ward_boundary}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let (res, _) = send(
        &e.app,
        join(
            "tok-levdex",
            json!({"points": polygons, "target": e.ward_boundary}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let (res, _) = send(
        &e.app,
        join(
            "tok-levdex",
            json!({"points": theirs, "target": e.ward_boundary}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    e.db.drop_db().await;
}

#[tokio::test]
async fn a_boundary_registered_before_the_copy_is_refused_with_a_clear_message() {
    let e = env().await;
    let u = e
        .ward_boundary
        .trim_start_matches("bnd_ke_")
        .split('_')
        .next()
        .unwrap()
        .to_string();
    let old = format!("bnd_old_{u}_adm3_2022");
    // A boundary registered before the copy existed: a record with no geometry_location.
    let codes = vec![boundary::CodeRow {
        code: "KE047001".into(),
        name: None,
        parent_code: None,
    }];
    boundary::insert(
        &e.db.pool,
        &NewBoundary {
            dataset: boundary_dataset(&old),
            spec: boundary_spec(None),
        },
        &codes,
    )
    .await
    .unwrap();
    let (res, body) = send(
        &e.app,
        join(
            "tok-levdex",
            json!({"points": format!("ds_points_{u}"), "target": old}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        json(&body)["error"]["message"],
        "boundary has no joinable geometry; register it again to join it."
    );
    e.db.drop_db().await;
}

#[tokio::test]
async fn the_generated_sql_is_accepted_for_a_bnd_prefixed_boundary() {
    // The boundary ID starts with `bnd_`; the join reads it through a server-chosen `ds_bnd_*` view.
    let e = env().await;
    assert!(e.ward_boundary.starts_with("bnd_"));
    let u = e
        .ward_boundary
        .trim_start_matches("bnd_ke_")
        .split('_')
        .next()
        .unwrap()
        .to_string();
    let (res, body) = send(
        &e.app,
        join(
            "tok-levdex",
            json!({"points": format!("ds_points_{u}"), "target": e.ward_boundary}),
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    e.db.drop_db().await;
}

#[tokio::test]
async fn a_boundary_registered_before_the_copy_joins_once_backfilled() {
    let e = env().await;
    let u = e
        .ward_boundary
        .trim_start_matches("bnd_ke_")
        .split('_')
        .next()
        .unwrap()
        .to_string();
    // The state of a boundary registered before the copy existed: no geometry_location.
    sqlx::query("UPDATE boundaries SET geometry_location = NULL WHERE id = $1")
        .bind(&e.ward_boundary)
        .execute(&e.db.pool)
        .await
        .unwrap();
    let (res, _) = send(
        &e.app,
        join(
            "tok-levdex",
            json!({"points": format!("ds_stages_{u}"), "target": e.ward_boundary}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // The backfill writes into the directory the app reads from (the first temp dir of `env`).
    let cfg = config_with(&[
        ("GEO_DATABASE_URL", e.db.url.as_str()),
        (
            "GEO_BOUNDARY_GEOMETRY_DIR",
            e._dirs[0].path().to_str().unwrap(),
        ),
    ])
    .register_config();
    let store = S3FileStore::new(s3()).unwrap();
    let report = geo_registry::boundary_register::backfill_all(&e.db.pool, &store, &cfg)
        .await
        .unwrap();
    assert_eq!(
        report,
        vec![(
            e.ward_boundary.clone(),
            geo_registry::boundary_register::Outcome::Filled
        )]
    );

    let (res, body) = send(
        &e.app,
        join(
            "tok-levdex",
            json!({"points": format!("ds_stages_{u}"), "target": e.ward_boundary, "aggregates": [{"column": "registrations", "fn": "sum"}]}),
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let out = json(&body);
    assert_eq!(out["summary"]["matched"], 500);
    assert_eq!(out["summary"]["areas"], 12);
    e.db.drop_db().await;
}

fn tool_call(token: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/llm/tools/spatial_join")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn the_spatial_join_tool_call_runs_the_same_join() {
    let e = env().await;
    let u = e
        .ward_boundary
        .trim_start_matches("bnd_ke_")
        .split('_')
        .next()
        .unwrap()
        .to_string();
    let args = json!({"points": format!("ds_points_{u}"), "target": e.ward_boundary});
    let (res, body) = send(&e.app, tool_call("tok-levdex", args.clone())).await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let tool = json(&body);
    assert_eq!(tool["kind"], "spatial_join");
    let (res, body) = send(&e.app, join("tok-levdex", args)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let http = json(&body);
    assert_eq!(tool["summary"], http["summary"]);
    assert_eq!(tool["row_count"], http["row_count"]);
    assert_eq!(
        table_rows(&e.app, tool["dataset_id"].as_str().unwrap()).await,
        table_rows(&e.app, http["dataset_id"].as_str().unwrap()).await
    );

    // The schema allows no other arguments, and neither does the call.
    for bad in [
        json!({"points": format!("ds_points_{u}"), "target": e.ward_boundary, "geometry": [[36.8, -1.3]]}),
        json!({"points": format!("ds_points_{u}"), "target": e.ward_boundary, "aggregates": [{"column": "visits", "fn": "sum", "where": "1=1"}]}),
    ] {
        let (res, _) = send(&e.app, tool_call("tok-levdex", bad.clone())).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{bad}");
        let (res, _) = send(&e.app, join("tok-levdex", bad.clone())).await;
        assert!(res.status().is_client_error(), "{bad}");
    }
    e.db.drop_db().await;
}
