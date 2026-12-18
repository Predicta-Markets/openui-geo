//! The tool executor (`POST /v1/llm/tools/{name}`) and the tool definitions (`GET /v1/llm/tools`).
//! Runs against the run's PostGIS and DuckDB, like the query tests.
mod common;
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{Kind, NewDataset, Source};
use serde_json::{Value, json};

fn testdata(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name);
    std::fs::canonicalize(p)
        .unwrap()
        .to_string_lossy()
        .to_string()
}

fn file_dataset(id: &str, owner: &str, file: &str) -> NewDataset {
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

fn pg_dataset(id: &str, owner: &str, location: &str) -> NewDataset {
    NewDataset {
        source: Source::Postgis,
        kind: Kind::Points,
        location: location.into(),
        ..file_dataset(id, owner, "stages_sample.geoparquet")
    }
}

fn call(token: &str, tool: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(format!("/v1/llm/tools/{tool}"))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn setup(extra: &[(&str, &str)]) -> (TestDb, geo_server::app::Router, PathBuf) {
    let db = TestDb::new().await;
    for (id, owner, f) in [
        ("ds_wards", "levdex", "nairobi_wards_sample.geoparquet"),
        ("ds_stages", "levdex", "stages_sample.geoparquet"),
        ("ds_secret", "other", "nairobi_wards_sample.geoparquet"),
    ] {
        geo_registry::insert(&db.pool, &file_dataset(id, owner, f))
            .await
            .unwrap();
    }
    sqlx::query("CREATE TABLE geo_data.llm_points (name text, geom geometry(Point, 4326))")
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO geo_data.llm_points SELECT 'p' || g, ST_SetSRID(ST_MakePoint(36 + g, -1), 4326) FROM generate_series(1, 30) g",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    geo_registry::insert(
        &db.pool,
        &pg_dataset("ds_pg", "levdex", "geo_data.llm_points"),
    )
    .await
    .unwrap();
    let dir = std::env::temp_dir().join(format!("geo-llm-{}", uuid::Uuid::new_v4().simple()));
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
async fn tool_definitions_come_in_each_format() {
    let app = router();
    let (res, body) = send(&app, get_with_token("/v1/llm/tools", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = json(&body);
    assert_eq!(list.as_array().unwrap().len(), 5);
    assert_eq!(list[0]["type"], "function");

    let (res, body) = send(
        &app,
        get_with_token("/v1/llm/tools?format=anthropic", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(json(&body)[0]["input_schema"].is_object());

    let (res, body) = send(
        &app,
        get_with_token("/v1/llm/tools?format=mcp", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(json(&body)[0]["inputSchema"].is_object());

    let (res, body) = send(
        &app,
        get_with_token("/v1/llm/tools?format=gemini", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");
}

#[tokio::test]
async fn list_and_describe_only_show_the_callers_datasets() {
    let (db, app, dir) = setup(&[]).await;
    let (res, body) = send(&app, call("tok-levdex", "list_datasets", json!({}))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let ids: Vec<String> = json(&body)["datasets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap().to_string())
        .collect();
    assert!(ids.contains(&"ds_wards".to_string()));
    assert!(!ids.contains(&"ds_secret".to_string()));

    let (res, body) = send(
        &app,
        call("tok-levdex", "describe_dataset", json!({"id": "ds_wards"})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&body)["kind"], "brief");
    assert_eq!(json(&body)["id"], "ds_wards");
    assert!(
        json(&body)["brief"]
            .as_str()
            .unwrap()
            .starts_with("ds_wards (vector)")
    );

    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "describe_dataset",
            json!({"id": "ds_wards", "detail": "full"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&body)["detail"], "full");

    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "describe_dataset",
            json!({"id": "ds_missing"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_error_shape(&body, "not_found");

    let (res, body) = send(
        &app,
        call("tok-levdex", "list_datasets", json!({"kind": "raster-ish"})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}

#[tokio::test]
async fn host_scoping_covers_list_describe_and_query() {
    let (db, app, dir) = setup(&[]).await;
    let (_, body) = send(&app, call("tok-levdex", "list_datasets", json!({}))).await;
    assert!(!body.windows(9).any(|w| w == b"ds_secret"));

    let (res, body) = send(
        &app,
        call("tok-levdex", "describe_dataset", json!({"id": "ds_secret"})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_error_shape(&body, "forbidden");

    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT * FROM ds_secret"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_error_shape(&body, "forbidden");

    // The other host sees its own dataset, and nothing of levdex's.
    let (res, _) = send(
        &app,
        call(
            "tok-other",
            "run_sql",
            json!({"sql": "SELECT pcode FROM ds_secret LIMIT 1"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let (res, _) = send(
        &app,
        call("tok-other", "describe_dataset", json!({"id": "ds_wards"})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}

#[tokio::test]
async fn run_sql_inline_rows_leave_geometry_out() {
    let (db, app, dir) = setup(&[]).await;
    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT pcode, ward_name, geometry FROM ds_wards ORDER BY pcode LIMIT 3"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = json(&body);
    assert_eq!(v["kind"], "rows");
    assert_eq!(v["row_count"], 3);
    assert_eq!(v["columns"], json!(["pcode", "ward_name"]));
    assert_eq!(v["geometry_columns_left_out"], json!(["geometry"]));
    assert!(
        v["summary"]
            .as_str()
            .unwrap()
            .contains("Geometry columns left out: geometry.")
    );
    for row in v["rows"].as_array().unwrap() {
        assert_eq!(
            row.as_object().unwrap().keys().cloned().collect::<Vec<_>>(),
            ["pcode", "ward_name"]
        );
    }
    // No WKB and no coordinates anywhere in the tool result.
    let text = String::from_utf8(body).unwrap();
    assert!(
        !text.contains("0103") && !text.contains("coordinates"),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}

#[tokio::test]
async fn run_sql_twenty_rows_is_inline_and_twenty_one_is_a_dataset() {
    let (db, app, dir) = setup(&[]).await;
    let (_, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT stage_id FROM ds_stages LIMIT 20"}),
        ),
    )
    .await;
    assert_eq!(json(&body)["kind"], "rows");
    assert_eq!(json(&body)["row_count"], 20);

    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT stage_id FROM ds_stages LIMIT 21"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = json(&body);
    assert_eq!(v["kind"], "dataset");
    assert_eq!(v["row_count"], 21);
    let id = v["dataset_id"].as_str().unwrap().to_string();
    assert!(id.starts_with("ds_"));
    assert!(v["summary"].as_str().unwrap().contains(&id));
    // The derived dataset is a normal dataset the caller can read.
    let (res, _) = send(
        &app,
        get_with_token(&format!("/v1/datasets/{id}"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}

#[tokio::test]
async fn run_sql_file_result_over_query_max_rows_is_materialized() {
    let (db, app, dir) = setup(&[("GEO_QUERY_MAX_ROWS", "10")]).await;
    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT stage_id FROM ds_stages"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = json(&body);
    assert_eq!(v["kind"], "dataset");
    assert_eq!(v["row_count"], 500);
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}

#[tokio::test]
async fn run_sql_postgis_over_twenty_rows_returns_a_short_message() {
    let (db, app, dir) = setup(&[]).await;
    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT name FROM ds_pg"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = json(&body);
    assert_eq!(v["kind"], "over_limit");
    assert_eq!(
        v["message"],
        "Result over 20 rows; add a LIMIT or aggregate."
    );
    assert!(v.get("rows").is_none());

    let (_, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT name, geom FROM ds_pg LIMIT 2"}),
        ),
    )
    .await;
    let v = json(&body);
    assert_eq!(v["kind"], "rows");
    assert_eq!(v["row_count"], 2);
    assert_eq!(v["geometry_columns_left_out"], json!(["geom"]));
    let text = String::from_utf8(body).unwrap();
    assert!(
        !text.contains("0101") && !text.contains("coordinates"),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}

#[tokio::test]
async fn run_sql_rejects_writes_and_unknown_datasets() {
    let (db, app, dir) = setup(&[]).await;
    for sql in ["DROP TABLE ds_wards", "SELECT 1"] {
        let (res, body) = send(&app, call("tok-levdex", "run_sql", json!({ "sql": sql }))).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{sql}");
        assert_error_shape(&body, "query_rejected");
    }
    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT * FROM ds_missing"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_error_shape(&body, "not_found");
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}

#[tokio::test]
async fn register_projection_is_not_available_yet() {
    let app = router();
    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "register_projection",
            json!({"name": "Baseline 2030", "location": "s3://x/y.parquet"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_IMPLEMENTED);
    assert_error_shape(&body, "not_implemented");

    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "register_projection",
            json!({"name": "x", "extra": 1}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");
}

#[tokio::test]
async fn unknown_tools_and_bad_arguments_have_the_error_shape() {
    let app = router();
    let (res, body) = send(&app, call("tok-levdex", "run_python", json!({}))).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_error_shape(&body, "not_found");

    let (res, body) = send(&app, call("tok-levdex", "run_sql", json!({"sql": 5}))).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");

    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT 1", "limit": 5}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");

    let bad = Request::builder()
        .method("POST")
        .uri("/v1/llm/tools/run_sql")
        .header("authorization", "Bearer tok-levdex")
        .body(Body::from("{not json"))
        .unwrap();
    let (res, body) = send(&app, bad).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");

    let (res, _) = send(&app, get("/v1/llm/tools/run_sql")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

/// The executor reaches SQL only through `run_guarded`. It may use the result shape helpers from
/// geo-query, but not the engines or the validator.
#[test]
fn the_executor_reaches_sql_only_through_run_guarded() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("src/llm.rs")];
    for entry in std::fs::read_dir(root.join("../geo-llm/src")).unwrap() {
        files.push(entry.unwrap().path());
    }
    let forbidden = [
        "geo_query::duck",
        "geo_query::pg",
        "geo_query::validate",
        "duck::",
        "pg::run",
        "materialize(",
        // Split so the architecture scan does not read this token as an sqlx call.
        concat!("sqlx", "::query"),
    ];
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        for token in forbidden {
            assert!(!src.contains(token), "{} uses {token}", f.display());
        }
    }
    assert!(
        std::fs::read_to_string(root.join("src/llm.rs"))
            .unwrap()
            .contains("run_guarded(")
    );
}

/// The canned `run_sql` result the fake-model test reads. Checked against the live executor; set
/// `GEO_UPDATE_FIXTURES=1` to rewrite it.
#[tokio::test]
async fn canned_run_sql_result_matches_the_fixture() {
    let (db, app, dir) = setup(&[]).await;
    let (res, body) = send(
        &app,
        call(
            "tok-levdex",
            "run_sql",
            json!({"sql": "SELECT pcode, ward_name, geometry FROM ds_wards ORDER BY pcode LIMIT 3"}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../testdata/llm/run_sql_inline.json");
    let pretty = format!("{}\n", serde_json::to_string_pretty(&json(&body)).unwrap());
    if std::env::var("GEO_UPDATE_FIXTURES").is_ok() {
        std::fs::write(&path, &pretty).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), pretty);
    let _ = std::fs::remove_dir_all(dir);
    db.drop_db().await;
}
