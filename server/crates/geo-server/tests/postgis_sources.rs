//! Live PostGIS sources (OUG-23): registration, the connection's role checks and the refusals.
//! Runs against the run's PostGIS in a throwaway database; the connection roles are created here
//! as non-superuser LOGIN roles with the privileges each test needs.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{TestDb, exec, json, role_url, router_with_pool, send};
use geo_server::config::Config;
use serde_json::{Value, json as j};

fn password() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn role_name() -> String {
    format!("geo_pg_{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

/// A router whose only configured connection is `levdex_ro`, logging in as `url`.
async fn app_for(db: &TestDb, url: &str) -> geo_server::app::Router {
    let connections = j!({ "levdex_ro": { "url": url, "max_age": 30 } }).to_string();
    let config: Config = common::config_with(&[("GEO_PG_CONNECTIONS", &connections)]);
    router_with_pool(
        config,
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    )
}

/// A non-superuser LOGIN role with the given privileges on `public.live_wards` only.
async fn login_role(db: &TestDb, grants: &str) -> (String, String) {
    let role = role_name();
    let pw = password();
    exec(
        &db.pool,
        &format!("CREATE ROLE {role} LOGIN PASSWORD '{pw}' NOSUPERUSER NOCREATEDB NOCREATEROLE"),
    )
    .await;
    exec(&db.pool, &format!("GRANT USAGE ON SCHEMA public TO {role}")).await;
    if !grants.is_empty() {
        exec(
            &db.pool,
            &format!("GRANT {grants} ON public.live_wards TO {role}"),
        )
        .await;
    }
    (role, pw)
}

async fn wards_table(db: &TestDb) {
    exec(
        &db.pool,
        "CREATE TABLE public.live_wards (id int, ward_name text, geom geometry(Polygon, 4326))",
    )
    .await;
    exec(
        &db.pool,
        "INSERT INTO public.live_wards VALUES \
         (1, 'Live one', ST_MakeEnvelope(36.70, -1.35, 36.75, -1.30, 4326)), \
         (2, 'Live two', ST_MakeEnvelope(36.75, -1.30, 36.80, -1.25, 4326)), \
         (3, 'Live three', ST_MakeEnvelope(36.80, -1.25, 36.85, -1.20, 4326))",
    )
    .await;
    exec(&db.pool, "ANALYZE public.live_wards").await;
}

fn post(body: &Value, token: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/datasets")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn register(app: &geo_server::app::Router, body: Value) -> (StatusCode, Value) {
    let (res, bytes) = send(app, post(&body, "tok-levdex")).await;
    let v = if bytes.is_empty() {
        Value::Null
    } else {
        json(&bytes)
    };
    (res.status(), v)
}

#[tokio::test]
async fn a_table_registers_with_estimates_and_a_short_brief() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    let app = app_for(&db, &role_url(&db.url, &role, &pw)).await;

    let (status, d) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    assert_eq!(d["source"], "postgis");
    assert_eq!(d["kind"], "vector");
    assert_eq!(d["connection"], "levdex_ro");
    assert_eq!(d["max_age"], Value::Null);
    assert_eq!(d["location"], "public.live_wards");
    assert_eq!(d["geometry_ref"]["column"], "geom");
    assert_eq!(d["crs_source"], "EPSG:4326");
    assert_eq!(d["row_count"], 3, "reltuples after ANALYZE");
    assert_eq!(d["extent"].as_array().map(Vec::len), Some(4), "{d}");
    assert_eq!(d["owner_host"], "levdex");
    let cols: Vec<&str> = d["schema"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(cols.contains(&"ward_name") && cols.contains(&"geom"), "{cols:?}");

    let id = d["id"].as_str().unwrap();
    let (res, bytes) = send(
        &app,
        common::get_with_token(&format!("/v1/datasets/{id}/brief"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let brief = json(&bytes)["brief"].as_str().unwrap().to_string();
    assert!(brief.contains("3 rows"), "{brief}");
    assert!(brief.contains("extent"), "{brief}");
    db.drop_db().await;
}

#[tokio::test]
async fn refusals_name_the_problem_and_store_nothing() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    let app = app_for(&db, &role_url(&db.url, &role, &pw)).await;
    let t = |extra: Value| {
        let mut b = j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"});
        b.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        b
    };
    let cases: Vec<(&str, Value)> = vec![
        (
            "unknown connection",
            j!({"source": "postgis", "connection": "nope", "table": "public.live_wards"}),
        ),
        ("a DSN in the body", t(j!({"dsn": "postgres://x:y@h/d"}))),
        ("a URL in the body", t(j!({"url": "postgres://x:y@h/d"}))),
        ("both table and function", t(j!({"function": "public.f"}))),
        (
            "neither table nor function",
            j!({"source": "postgis", "connection": "levdex_ro"}),
        ),
        ("a system schema", t(j!({"table": "pg_catalog.pg_class"}))),
        ("information_schema", t(j!({"table": "information_schema.tables"}))),
        ("a missing table", t(j!({"table": "public.nope"}))),
        ("a bad identifier", t(j!({"table": "public.live_wards; drop table x"}))),
        ("max_age zero", t(j!({"max_age": 0}))),
        ("an unknown source", j!({"source": "duckdb", "connection": "levdex_ro", "table": "public.live_wards"})),
    ];
    for (what, body) in cases {
        let (status, v) = register(&app, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{what}: {v}");
        assert!(v["error"]["message"].is_string(), "{what}");
        assert!(!v.to_string().contains("postgres://"), "{what}: {v}");
    }
    let (status, _) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "the valid form still works");
    db.drop_db().await;
}

#[tokio::test]
async fn a_role_that_can_write_the_table_is_refused() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT, INSERT").await;
    let app = app_for(&db, &role_url(&db.url, &role, &pw)).await;
    let (status, v) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("write"));
    db.drop_db().await;
}

#[tokio::test]
async fn superuser_and_server_file_roles_are_refused() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    // The admin role of the run. Only meaningful when it is a superuser; the test says so if not.
    let is_super: bool = sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    if is_super {
        let app = app_for(&db, &db.url).await;
        let (status, v) = register(
            &app,
            j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["error"]["message"].as_str().unwrap().contains("superuser"));
    }

    let (role, pw) = login_role(&db, "SELECT").await;
    exec(&db.pool, &format!("GRANT pg_read_server_files TO {role}")).await;
    let app = app_for(&db, &role_url(&db.url, &role, &pw)).await;
    let (status, v) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("server files"));
    db.drop_db().await;
}

#[tokio::test]
async fn dblink_installed_is_refused() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    exec(&db.pool, "CREATE EXTENSION IF NOT EXISTS dblink").await;
    let app = app_for(&db, &role_url(&db.url, &role, &pw)).await;
    let (status, v) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("dblink"));
    db.drop_db().await;
}

/// Creates `public.<name>(z int, x int, y int, query json) returns bytea`, with the given extra clause.
async fn tile_function(db: &TestDb, name: &str, args: &str, extra: &str) {
    exec(
        &db.pool,
        &format!(
            "CREATE FUNCTION public.{name}({args}) RETURNS bytea LANGUAGE sql STABLE {extra} AS \
             $$ SELECT '\\x00'::bytea $$"
        ),
    )
    .await;
}

#[tokio::test]
async fn function_sources_must_have_the_tile_signature_and_be_invoker() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    tile_function(&db, "tile_ok", "z int, x int, y int, query json", "").await;
    tile_function(&db, "tile_definer", "z int, x int, y int, query json", "SECURITY DEFINER").await;
    tile_function(&db, "tile_wrong", "z int, x int, y int", "").await;
    exec(
        &db.pool,
        "GRANT EXECUTE ON FUNCTION public.tile_ok(int, int, int, json) TO PUBLIC",
    )
    .await;
    let app = app_for(&db, &role_url(&db.url, &role, &pw)).await;

    let (status, d) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "function": "public.tile_ok"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    assert_eq!(d["provenance"]["postgis_object"], "function");
    assert_eq!(d["location"], "public.tile_ok");
    assert_eq!(d["row_count"], Value::Null);
    assert_eq!(d["extent"], Value::Null);
    assert!(d["schema"]["function"]["signature"].as_str().unwrap().contains("query json"));

    for (fname, what) in [("tile_definer", "SECURITY DEFINER"), ("tile_wrong", "signature"), ("nope", "missing")] {
        let (status, v) = register(
            &app,
            j!({"source": "postgis", "connection": "levdex_ro", "function": format!("public.{fname}")}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{what}: {v}");
        if what == "SECURITY DEFINER" {
            assert!(v["error"]["message"].as_str().unwrap().contains("SECURITY DEFINER"));
        }
    }
    db.drop_db().await;
}
