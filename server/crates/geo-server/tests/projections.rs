//! `POST /v1/projections` against the run's PostGIS. The projection file comes from an in-memory
//! fixture source, so no test reaches the network.

mod common;

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{
    Blocker, BoundarySpec, CodeRow, Dataset, FileStore, Kind, NewBoundary, NewDataset, Removal,
    Source,
};
use serde_json::{Value, json};

const TESTDATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../testdata");
const PROJ_URL: &str = "https://projections.example.org/projection_sample.parquet";
const CSV_URL: &str = "https://projections.example.org/projection.csv";

/// The canonical absolute path of a file under testdata/, as the registry stores it.
fn canonical(rel: &str) -> String {
    std::fs::canonicalize(format!("{TESTDATA}/{rel}"))
        .unwrap()
        .display()
        .to_string()
}

fn local_root() -> String {
    std::fs::canonicalize(TESTDATA)
        .unwrap()
        .display()
        .to_string()
}

struct Recording(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl FileStore for Recording {
    async fn remove(&self, d: &Dataset) -> Result<(), String> {
        self.0.lock().unwrap().push(d.id.clone());
        Ok(())
    }

    async fn put_file(&self, key: &str, _path: &std::path::Path) -> Result<String, String> {
        Ok(format!("s3://test-bucket/{key}"))
    }
}

fn dataset(id: &str, kind: Kind, owner: &str, location: String) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind,
        source: Source::Duckdb,
        name: id.into(),
        location,
        geometry_ref: None,
        tiles_path: None,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({"columns": [{"name": "pcode", "type": "string"}]}),
        provenance: json!({}),
        owner_host: owner.into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: Some(12),
        extent: None,
        stats: None,
    }
}

struct Env {
    db: TestDb,
    app: geo_server::app::Router,
    store: Arc<Recording>,
}

/// Wards (owned by levdex) plus datasets that exercise each refusal. `local_root` sets
/// GEO_LOCAL_DATA_DIR to testdata/.
async fn setup(with_root: bool, extra: &[(&str, &str)], files: Vec<(&str, Vec<u8>)>) -> Env {
    setup_store(with_root, extra, files, false).await
}

/// As `setup`; `no_files` swaps in a store that keeps no files, as a server without S3 settings has.
async fn setup_store(
    with_root: bool,
    extra: &[(&str, &str)],
    files: Vec<(&str, Vec<u8>)>,
    no_files: bool,
) -> Env {
    let db = TestDb::new().await;
    let wards = canonical("nairobi_wards_sample.geoparquet");
    let rows = vec![
        dataset("ds_wards", Kind::Vector, "levdex", wards.clone()),
        dataset("ds_other", Kind::Vector, "other", wards.clone()),
        dataset("ds_tbl", Kind::Table, "levdex", wards.clone()),
        dataset(
            "ds_s3",
            Kind::Vector,
            "levdex",
            "s3://openui-geo/wards.geoparquet".into(),
        ),
        dataset(
            "ds_outside",
            Kind::Vector,
            "levdex",
            format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR")),
        ),
        dataset(
            "ds_dotdot",
            Kind::Vector,
            "levdex",
            "../testdata/nairobi_wards_sample.geoparquet".into(),
        ),
    ];
    for d in &rows {
        geo_registry::insert(&db.pool, d).await.unwrap();
    }
    let root = local_root();
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    if with_root {
        pairs.push(("GEO_LOCAL_DATA_DIR", root.as_str()));
    }
    pairs.extend_from_slice(extra);
    let store = Arc::new(Recording(Mutex::new(vec![])));
    let source = FixtureSource {
        files: files.into_iter().map(|(u, b)| (u.to_string(), b)).collect(),
    };
    let served: Arc<dyn FileStore> = if no_files {
        Arc::new(geo_registry::LoggingFileStore)
    } else {
        store.clone()
    };
    let app = router_with_sources(
        config_with(&pairs),
        db.pool.clone(),
        served,
        Arc::new(source),
    );
    Env { db, app, store }
}

fn body(overrides: Value) -> Value {
    let mut v = json!({
        "url": PROJ_URL,
        "geometry_ref": {"dataset_id": "ds_wards"},
        "join_key": "pcode",
        "units": "people",
        "provenance": {
            "method": "synthetic growth",
            "parameters": {"growth": 0.04},
            "input_dataset_versions": {"ds_wards": "v1"},
            "run_reference": "run-123"
        }
    });
    for (k, val) in overrides.as_object().unwrap() {
        v[k] = val.clone();
    }
    v
}

fn post(path: &str, token: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn register(env: &Env, token: &str, body: &Value) -> (StatusCode, Value) {
    let (res, bytes) = send(&env.app, post("/v1/projections", token, body)).await;
    (res.status(), json(&bytes))
}

fn violations(v: &Value) -> Vec<String> {
    v["error"]["detail"]["violations"]
        .as_array()
        .map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    std::fs::read(format!("{TESTDATA}/{name}")).unwrap()
}

/// A CSV file with the contract header and the given data rows.
fn csv(rows: &[&str]) -> String {
    let mut s = String::from("feature_id,period,scenario,value,low,high,is_projected,method\n");
    for r in rows {
        s.push_str(r);
        s.push('\n');
    }
    s
}

fn csv_file(rows: &[&str]) -> Vec<u8> {
    csv(rows).into_bytes()
}

#[tokio::test]
async fn registers_the_fixture_and_stores_the_contract_fields() {
    let env = setup(
        true,
        &[],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    let before = chrono::Utc::now();
    let (status, v) = register(&env, "tok-levdex", &body(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("proj_"), "{id}");

    let s = &v["summary"];
    assert_eq!(s["row_count"], 432);
    assert_eq!(s["periods"][0], "2019");
    assert_eq!(s["periods"][11], "2030");
    assert_eq!(s["scenarios"], json!(["baseline", "high", "low"]));
    assert_eq!(s["share_with_intervals"], 0.5);
    let value_col = s["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "value")
        .unwrap();
    assert_eq!(value_col["unit"], "people");
    let id_col = s["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "feature_id")
        .unwrap();
    assert!(id_col.get("unit").is_none());

    let d = geo_registry::get(&env.db.pool, &id).await.unwrap().unwrap();
    assert_eq!(d.kind, Kind::Projection);
    assert_eq!(d.source, Source::Duckdb);
    assert_eq!(
        d.location,
        format!("s3://test-bucket/datasets/{id}/data.parquet")
    );
    assert!(d.managed);
    assert!(!d.pinned);
    assert_eq!(d.owner_host, "levdex");
    assert_eq!(
        d.geometry_ref,
        Some(json!({"dataset_id": "ds_wards", "join_key": "pcode"}))
    );
    assert_eq!(d.crs_source.as_deref(), Some("EPSG:4326"));
    assert_eq!(d.row_count, Some(432));
    assert_eq!(d.extent, None);
    assert_eq!(d.provenance["method"], "synthetic growth");
    assert_eq!(d.provenance["parameters"]["growth"], 0.04);
    assert_eq!(d.provenance["run_reference"], "run-123");
    assert_eq!(d.provenance["source_url"], PROJ_URL);
    let schema_value = d.schema["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "value")
        .unwrap();
    assert_eq!(schema_value["unit"], "people");
    let stats = d.stats.unwrap();
    assert_eq!(stats["samples"].as_array().unwrap().len(), 5);
    assert_eq!(stats["samples"][0]["feature_id"], "KE047001");
    assert!(stats["columns"]["value"]["min"].is_number());
    assert!(stats["columns"]["value"]["max"].is_number());
    assert!(stats["columns"]["value"]["mean"].is_number());
    // Default TTL is GEO_PROJECTION_TTL_DAYS (7).
    let expires = chrono::DateTime::parse_from_rfc3339(d.expires_at.as_deref().unwrap()).unwrap();
    let days = (expires.with_timezone(&chrono::Utc) - before).num_hours() as f64 / 24.0;
    assert!((6.9..=7.1).contains(&days), "expires in {days} days");
    env.db.drop_db().await;
}

/// Registers the sample wards as boundary `id` in the catalog, with the codes read from the
/// GeoParquet fixture.
async fn ward_boundary(pool: &sqlx::PgPool, id: &str) {
    let file = std::fs::File::open(format!("{TESTDATA}/nairobi_wards_sample.geoparquet")).unwrap();
    let limits = geo_projection::Limits {
        max_bytes: 64 * 1024 * 1024,
        max_rows: 100_000,
    };
    let mut codes: Vec<String> = geo_projection::read_join_keys(file, "pcode", limits)
        .unwrap()
        .into_iter()
        .collect();
    codes.sort();
    let rows: Vec<CodeRow> = codes
        .into_iter()
        .map(|code| CodeRow {
            code,
            name: None,
            parent_code: None,
        })
        .collect();
    let nb = NewBoundary {
        dataset: NewDataset {
            source: Source::Pmtiles,
            location: format!("s3://openui-geo/boundaries/{id}.pmtiles"),
            managed: true,
            row_count: Some(rows.len() as i64),
            ..dataset(id, Kind::Boundary, "levdex", String::new())
        },
        spec: BoundarySpec {
            code_field: "pcode".into(),
            code_system: "pcode".into(),
            level: "adm3".into(),
            parent: None,
            parent_code_field: None,
            vintage: "2022".into(),
            name_field: None,
            unit_label: Some("ward".into()),
            source_name: "Host survey".into(),
            licence: "CC-BY-4.0".into(),
            min_zoom: None,
            max_zoom: None,
            repaired_count: 0,
            geometry_location: None,
        },
    };
    geo_registry::boundary::insert(pool, &nb, &rows)
        .await
        .unwrap();
}

#[tokio::test]
async fn joins_to_a_catalog_boundary_by_its_codes() {
    // No GEO_LOCAL_DATA_DIR: a boundary's codes come from the catalog, not a file.
    let env = setup(
        false,
        &[],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    ward_boundary(&env.db.pool, "bnd_ke_wards_2022").await;
    let geometry_ref = json!({"geometry_ref": {"dataset_id": "bnd_ke_wards_2022"}});

    // The join key must be the boundary's code field.
    let mut wrong = body(geometry_ref.clone());
    wrong["join_key"] = json!("ward_name");
    let (status, v) = register(&env, "tok-levdex", &wrong).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("join_key must be the boundary's code field pcode"),
        "{v}"
    );

    let (status, v) = register(&env, "tok-levdex", &body(geometry_ref)).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let d = geo_registry::get(&env.db.pool, &id).await.unwrap().unwrap();
    assert_eq!(
        d.geometry_ref,
        Some(json!({"boundary": "bnd_ke_wards_2022", "join_key": "pcode"}))
    );

    // The boundary cannot go while the projection names it.
    let removal = geo_registry::remove(
        &env.db.pool,
        &geo_registry::LoggingFileStore,
        "bnd_ke_wards_2022",
        false,
    )
    .await
    .unwrap();
    assert!(
        matches!(removal, Removal::Blocked(Blocker::Referenced)),
        "{removal:?}"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn ttl_and_pin_come_from_the_request() {
    let env = setup(
        true,
        &[],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    let before = chrono::Utc::now();
    let (status, v) = register(
        &env,
        "tok-levdex",
        &body(json!({"ttl_days": 2, "pinned": true})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let d = geo_registry::get(&env.db.pool, v["id"].as_str().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert!(d.pinned);
    let expires = chrono::DateTime::parse_from_rfc3339(d.expires_at.as_deref().unwrap()).unwrap();
    let days = (expires.with_timezone(&chrono::Utc) - before).num_hours() as f64 / 24.0;
    assert!((1.9..=2.1).contains(&days), "expires in {days} days");
    env.db.drop_db().await;
}

#[tokio::test]
async fn wrong_type_file_is_rejected_with_the_violation_list() {
    let rows = [
        "KE047001,2024,baseline,750.05,,,false,observed",
        "KE047001,2025x,baseline,780.05,741.05,819.05,true,synthetic growth",
        "KE047001,2026,baseline,780.05,741.05,819.05,maybe,synthetic growth",
    ];
    let env = setup(true, &[], vec![(CSV_URL, csv_file(&rows))]).await;
    let (status, v) = register(&env, "tok-levdex", &body(json!({"url": CSV_URL}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"]["code"], "bad_request");
    let list = violations(&v);
    assert!(
        list.contains(
            &"row 2: period must be a date or an integer year, got \"2025x\"".to_string()
        ),
        "{list:?}"
    );
    assert!(
        list.contains(
            &"row 3: is_projected must be true, false, 1 or 0, got \"maybe\"".to_string()
        ),
        "{list:?}"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn missing_column_and_unknown_feature_ids_are_rejected() {
    let missing = "feature_id,period,scenario,value,high,is_projected,method\nKE047001,2025,baseline,1,,true,m\nKE047001,2024,baseline,1,,false,m\n";
    let env = setup(true, &[], vec![(CSV_URL, missing.as_bytes().to_vec())]).await;
    let (status, v) = register(&env, "tok-levdex", &body(json!({"url": CSV_URL}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(violations(&v), ["missing column: low"]);
    env.db.drop_db().await;

    let rows = [
        "KE999999,2024,baseline,750.05,,,false,observed",
        "KE999999,2025,baseline,780.05,741.05,819.05,true,m",
    ];
    let env = setup(true, &[], vec![(CSV_URL, csv_file(&rows))]).await;
    let (status, v) = register(&env, "tok-levdex", &body(json!({"url": CSV_URL}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let list = violations(&v);
    assert!(list[0].starts_with("2 rows have a feature_id that is not in the geometry_ref dataset; first 20 unmatched IDs: KE999999"), "{list:?}");
    env.db.drop_db().await;
}

#[tokio::test]
async fn oversize_file_names_the_limit() {
    // The same limit applies to the geometry_ref read, so pick one the wards file fits under.
    let wards_len = std::fs::metadata(format!("{TESTDATA}/nairobi_wards_sample.geoparquet"))
        .unwrap()
        .len();
    let limit = (wards_len + 1000).to_string();
    let env = setup(
        true,
        &[("GEO_PROJECTION_MAX_BYTES", limit.as_str())],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    let (status, v) = register(&env, "tok-levdex", &body(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let message = format!("the file is larger than {limit} bytes");
    assert!(
        violations(&v).contains(&message)
            || v["error"]["message"].as_str().unwrap().contains(&message),
        "{v}"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn too_many_rows_names_the_limit() {
    let env = setup(
        true,
        &[("GEO_PROJECTION_MAX_ROWS", "10")],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    let (status, v) = register(&env, "tok-levdex", &body(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(
        violations(&v)
            .iter()
            .any(|m| m.contains("more than 10 rows; the limit is 10")),
        "{v}"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn private_url_is_rejected_before_any_request() {
    let env = setup(true, &[], vec![]).await;
    let (status, v) = register(
        &env,
        "tok-levdex",
        &body(json!({"url": "http://127.0.0.1/projection_sample.parquet"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["error"]["message"], "url rejected: the address is a loopback address",
        "{v}"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn upload_and_bad_ttl_are_rejected() {
    let env = setup(true, &[], vec![]).await;
    let (status, v) = register(
        &env,
        "tok-levdex",
        &body(json!({"url": null, "upload": {"name": "x.csv"}})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["error"]["message"],
        "upload is not supported yet; send a url"
    );
    for ttl in [json!(0), json!(366)] {
        let (status, v) = register(&env, "tok-levdex", &body(json!({"ttl_days": ttl}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    }
    env.db.drop_db().await;
}

#[tokio::test]
async fn geometry_ref_refusals() {
    let env = setup(
        true,
        &[],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    let cases = [
        ("ds_nope", "tok-levdex", StatusCode::NOT_FOUND),
        ("ds_other", "tok-levdex", StatusCode::FORBIDDEN),
        ("ds_wards", "tok-other", StatusCode::FORBIDDEN),
        ("ds_tbl", "tok-levdex", StatusCode::BAD_REQUEST),
        ("ds_s3", "tok-levdex", StatusCode::BAD_REQUEST),
        ("ds_outside", "tok-levdex", StatusCode::BAD_REQUEST),
        ("ds_dotdot", "tok-levdex", StatusCode::BAD_REQUEST),
    ];
    for (dataset_id, token, expected) in cases {
        let (status, v) = register(
            &env,
            token,
            &body(json!({"geometry_ref": {"dataset_id": dataset_id}})),
        )
        .await;
        assert_eq!(status, expected, "{dataset_id}: {v}");
    }
    let (_, v) = register(
        &env,
        "tok-levdex",
        &body(json!({"geometry_ref": {"dataset_id": "ds_outside"}})),
    )
    .await;
    assert_eq!(
        v["error"]["message"],
        "geometry_ref location is outside the data root"
    );
    let (_, v) = register(
        &env,
        "tok-levdex",
        &body(json!({"geometry_ref": {"dataset_id": "ds_dotdot"}})),
    )
    .await;
    assert_eq!(
        v["error"]["message"],
        "geometry_ref location is outside the data root"
    );
    let (_, v) = register(
        &env,
        "tok-levdex",
        &body(json!({"geometry_ref": {"dataset_id": "ds_s3"}})),
    )
    .await;
    assert_eq!(
        v["error"]["message"],
        "geometry_ref storage not supported yet"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn unset_local_root_means_no_local_geometry_reads() {
    let env = setup(
        false,
        &[],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    let (status, v) = register(&env, "tok-levdex", &body(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["error"]["message"],
        "geometry_ref storage not supported yet"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn join_key_missing_from_the_geometry_file_is_rejected() {
    let env = setup(
        true,
        &[],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    let (status, v) = register(
        &env,
        "tok-levdex",
        &body(json!({"join_key": "no_such_column"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        violations(&v)[0]
            .contains("join_key column no_such_column is not in the geometry_ref dataset"),
        "{v}"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn expired_projections_go_unless_pinned() {
    let env = setup(
        true,
        &[],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    let (_, a) = register(&env, "tok-levdex", &body(json!({}))).await;
    let (_, b) = register(&env, "tok-levdex", &body(json!({}))).await;
    let a = a["id"].as_str().unwrap().to_string();
    let b = b["id"].as_str().unwrap().to_string();

    let (status, _) = send_status(
        &env,
        post(&format!("/v1/datasets/{b}/pin"), "tok-levdex", &json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    sqlx::query(
        "UPDATE datasets SET expires_at = now() - interval '1 day' WHERE kind = 'projection'",
    )
    .execute(&env.db.pool)
    .await
    .unwrap();
    let removed = geo_server::expiry::run_once(&env.db.pool, env.store.as_ref()).await;
    assert_eq!(removed, std::slice::from_ref(&a));
    assert!(geo_registry::get(&env.db.pool, &a).await.unwrap().is_none());
    let kept = geo_registry::get(&env.db.pool, &b).await.unwrap().unwrap();
    assert!(kept.pinned);
    assert_eq!(
        *env.store.0.lock().unwrap(),
        std::slice::from_ref(&a),
        "the expired projection's stored copy is removed, and the pinned one's is kept"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn non_owner_cannot_pin_a_projection() {
    let env = setup(
        true,
        &[],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
    )
    .await;
    let (_, a) = register(&env, "tok-levdex", &body(json!({}))).await;
    let id = a["id"].as_str().unwrap();
    let (status, _) = send_status(
        &env,
        post(&format!("/v1/datasets/{id}/pin"), "tok-other", &json!({})),
    )
    .await;
    assert!(
        status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND,
        "{status}"
    );
    let d = geo_registry::get(&env.db.pool, id).await.unwrap().unwrap();
    assert!(!d.pinned);
    env.db.drop_db().await;
}

async fn send_status(env: &Env, req: Request<Body>) -> (StatusCode, Vec<u8>) {
    let (res, bytes) = send(&env.app, req).await;
    (res.status(), bytes)
}

#[tokio::test]
async fn registration_needs_managed_storage() {
    let env = setup_store(
        true,
        &[],
        vec![(PROJ_URL, fixture_bytes("projection_sample.parquet"))],
        true,
    )
    .await;
    let (status, v) = register(&env, "tok-levdex", &body(json!({}))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("managed storage is not configured"),
        "{v}"
    );
}
