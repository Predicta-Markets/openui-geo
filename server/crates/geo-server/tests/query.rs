mod common;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{Kind, NewDataset, Source};
use serde_json::{Value, json};

fn testdata(name: &str) -> String {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name);
    std::fs::canonicalize(p)
        .unwrap()
        .to_string_lossy()
        .to_string()
}

fn new(id: &str, owner: &str, file: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind: Kind::Vector,
        source: Source::Duckdb,
        name: id.into(),
        location: testdata(file),
        geometry_ref: None,
        tiles_path: None,
        crs_source: None,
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

fn post(token: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/query")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn setup(extra: &[(&str, &str)]) -> (TestDb, geo_server::app::Router, std::path::PathBuf) {
    let db = TestDb::new().await;
    for (id, owner, f) in [
        ("ds_wards", "levdex", "nairobi_wards_sample.geoparquet"),
        ("ds_stages", "levdex", "stages_sample.geoparquet"),
        ("ds_secret", "other", "nairobi_wards_sample.geoparquet"),
    ] {
        geo_registry::insert(&db.pool, &new(id, owner, f))
            .await
            .unwrap();
    }
    let dir = std::env::temp_dir().join(format!("geo-derived-{}", uuid::Uuid::new_v4().simple()));
    let derived = dir.to_string_lossy().to_string();
    let mut pairs = vec![("GEO_QUERY_DERIVED_DIR", derived.as_str())];
    pairs.extend_from_slice(extra);
    let app = router_with_pool(
        config_with(&pairs),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    (db, app, dir)
}

#[tokio::test]
async fn arrow_and_json_results() {
    let (db, app, dir) = setup(&[]).await;
    let (res, body) = send(
        &app,
        post(
            "tok-levdex",
            json!({"sql": "SELECT pcode, geometry FROM ds_wards"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()["content-type"],
        "application/vnd.apache.arrow.stream"
    );
    let reader =
        arrow::ipc::reader::StreamReader::try_new(std::io::Cursor::new(body), None).unwrap();
    let schema = reader.schema();
    assert_eq!(
        schema
            .field_with_name("geometry")
            .unwrap()
            .metadata()
            .get("ARROW:extension:name")
            .map(String::as_str),
        Some("geoarrow.wkb")
    );
    assert_eq!(reader.map(|b| b.unwrap().num_rows()).sum::<usize>(), 12);

    let (res, body) = send(
        &app,
        post(
            "tok-levdex",
            json!({"sql": "SELECT pcode FROM ds_wards LIMIT 3", "format": "json"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = json(&body);
    assert_eq!(v["row_count"], 3);
    assert_eq!(v["columns"], json!(["pcode"]));
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}

#[tokio::test]
async fn errors_have_the_error_shape() {
    let (db, app, dir) = setup(&[]).await;
    for (sql, status, code) in [
        ("DROP TABLE ds_wards", 400, "query_rejected"),
        (
            "SELECT * FROM read_csv('/etc/passwd')",
            400,
            "query_rejected",
        ),
        ("SELECT * FROM ds_missing", 404, "not_found"),
        ("SELECT * FROM ds_secret", 403, "forbidden"),
        // A CTE named like another host's dataset is rejected, never authorised as a CTE.
        (
            "WITH ds_secret AS (SELECT 1 AS x) SELECT * FROM ds_secret",
            400,
            "query_rejected",
        ),
        ("SELECT * FROM main.ds_secret", 400, "query_rejected"),
        ("SELECT 1", 400, "query_rejected"),
    ] {
        let (res, body) = send(&app, post("tok-levdex", json!({ "sql": sql }))).await;
        assert_eq!(res.status().as_u16(), status, "{sql}");
        assert_error_shape(&body, code);
    }
    let (res, _) = send(
        &app,
        Request::builder()
            .method("POST")
            .uri("/v1/query")
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}

#[tokio::test]
async fn row_limit_error_and_timeout_shapes() {
    let (db, app, dir) = setup(&[("GEO_QUERY_MAX_ROWS", "10")]).await;
    let (res, body) = send(
        &app,
        post(
            "tok-levdex",
            json!({"sql": "SELECT * FROM ds_stages", "materialize": false}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_error_shape(&body, "row_limit");
    assert_eq!(json(&body)["error"]["detail"]["max_rows"], 10);
    db.drop_db().await;

    let slow = "SELECT count(*) FROM ds_stages a, ds_stages b, ds_stages c, ds_stages d WHERE ST_Distance(a.geometry, d.geometry) + a.registrations < -1";

    // Under the default cost guard (OUG-19) this runaway join is refused before it runs.
    let (db, app, dir2) = setup(&[("GEO_QUERY_TIMEOUT_MS", "300")]).await;
    let (res, body) = send(&app, post("tok-levdex", json!({ "sql": slow }))).await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_error_shape(&body, "query_estimate_too_large");
    db.drop_db().await;

    // With the cost guard lifted, the timeout is still the backstop.
    let (db, app, dir3) = setup(&[
        ("GEO_QUERY_TIMEOUT_MS", "300"),
        ("GEO_QUERY_MAX_ESTIMATED_ROWS", "18446744073709551615"),
    ])
    .await;
    let (res, body) = send(&app, post("tok-levdex", json!({ "sql": slow }))).await;
    assert_eq!(res.status(), StatusCode::GATEWAY_TIMEOUT);
    assert_error_shape(&body, "query_timeout");
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
    let _ = std::fs::remove_dir_all(dir3);
    db.drop_db().await;
}

#[tokio::test]
async fn materialize_registers_a_derived_dataset() {
    let (db, app, dir) = setup(&[("GEO_QUERY_MAX_ROWS", "10")]).await;
    // Over the limit: written as a dataset instead of failing.
    let (res, body) = send(
        &app,
        post("tok-levdex", json!({"sql": "SELECT * FROM ds_stages"})),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let v = json(&body);
    assert_eq!(v["row_count"], 500);
    let id = v["dataset_id"].as_str().unwrap().to_string();
    let d = geo_registry::get(&db.pool, &id).await.unwrap().unwrap();
    assert!(d.managed && d.expires_at.is_some());
    assert_eq!(d.owner_host, "levdex");
    assert_eq!(d.kind, Kind::Vector);
    assert!(std::path::Path::new(&d.location).starts_with(std::fs::canonicalize(&dir).unwrap()));

    // The derived dataset is queryable by its ID, by its owner only.
    let (res, body) = send(
        &app,
        post(
            "tok-levdex",
            json!({"sql": format!("SELECT count(*) AS n FROM {id}"), "format": "json"}),
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert_eq!(json(&body)["rows"][0]["n"], 500);
    let (res, _) = send(
        &app,
        post("tok-other", json!({"sql": format!("SELECT * FROM {id}")})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Flag set: a small result is written too.
    let (res, body) = send(
        &app,
        post(
            "tok-levdex",
            json!({"sql": "SELECT pcode FROM ds_wards", "materialize": true}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&body)["row_count"], 12);
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}
