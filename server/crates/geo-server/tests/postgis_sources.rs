//! Live PostGIS sources (OUG-23): registration, the connection's role checks and the refusals.
//! Runs against the run's PostGIS in a throwaway database; the connection roles are created here
//! as non-superuser LOGIN roles with the privileges each test needs.

mod common;

use std::io::Read;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{TestDb, exec, json, role_url, router_with_pool, send};
use geo_server::config::Config;
use serde_json::{Value, json as j};

fn has(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

fn gunzip(b: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    flate2::read::GzDecoder::new(b)
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn password() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn role_name() -> String {
    format!(
        "geo_pg_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    )
}

/// A router with the given `GEO_PG_CONNECTIONS` value.
async fn app_with(db: &TestDb, connections: Value) -> geo_server::app::Router {
    let connections = connections.to_string();
    let config: Config = common::config_with(&[
        ("GEO_PG_CONNECTIONS", &connections),
        ("GEO_PUBLIC_URL", "http://geo.test"),
    ]);
    router_with_pool(
        config,
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    )
}

/// A router whose only configured connection is `levdex_ro`, logging in as `url`, open to every host.
async fn app_for(db: &TestDb, url: &str) -> geo_server::app::Router {
    app_scoped(db, url, None).await
}

/// Like `app_for`, with the connection's `hosts` scope (OUG-47) when given.
async fn app_scoped(db: &TestDb, url: &str, hosts: Option<Value>) -> geo_server::app::Router {
    let mut conn = j!({ "url": url, "max_age": 30 });
    if let Some(h) = hosts {
        conn["hosts"] = h;
    }
    app_with(db, j!({ "levdex_ro": conn })).await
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
    register_as(app, "tok-levdex", body).await
}

/// Register with the bearer token of a given host.
async fn register_as(
    app: &geo_server::app::Router,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let (res, bytes) = send(app, post(&body, token)).await;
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
    assert!(
        cols.contains(&"ward_name") && cols.contains(&"geom"),
        "{cols:?}"
    );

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
        let mut b =
            j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"});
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
        (
            "information_schema",
            t(j!({"table": "information_schema.tables"})),
        ),
        ("a missing table", t(j!({"table": "public.nope"}))),
        (
            "a bad identifier",
            t(j!({"table": "public.live_wards; drop table x"})),
        ),
        ("max_age zero", t(j!({"max_age": 0}))),
        (
            "an unknown source",
            j!({"source": "duckdb", "connection": "levdex_ro", "table": "public.live_wards"}),
        ),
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
    let is_super: bool =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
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
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .contains("superuser")
        );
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
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("server files")
    );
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

#[tokio::test]
async fn a_scoped_connection_refuses_other_hosts_like_an_unknown_name() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    let app = app_scoped(&db, &role_url(&db.url, &role, &pw), Some(j!(["levdex"]))).await;

    let (status, v) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "the allowed host registers: {v}"
    );

    // Host levdex asks for a name that does not exist; host other asks for levdex_ro, which is
    // scoped to levdex. The answers must match exactly once the name is replaced.
    let (s_unknown, v_unknown) = register_as(
        &app,
        "tok-levdex",
        j!({"source": "postgis", "connection": "nope_ro", "table": "public.live_wards"}),
    )
    .await;
    let (s_scoped, v_scoped) = register_as(
        &app,
        "tok-other",
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(s_unknown, StatusCode::BAD_REQUEST, "{v_unknown}");
    assert_eq!(s_scoped, StatusCode::BAD_REQUEST, "{v_scoped}");
    assert_eq!(
        v_unknown.to_string().replace("nope_ro", "NAME"),
        v_scoped.to_string().replace("levdex_ro", "NAME"),
    );
    assert_eq!(
        v_scoped["error"]["message"],
        "Connection \"levdex_ro\" is not configured on this server."
    );
    db.drop_db().await;
}

#[tokio::test]
async fn a_refused_request_never_reaches_the_scoped_role() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    let app = app_scoped(&db, &role_url(&db.url, &role, &pw), Some(j!(["levdex"]))).await;

    // A fresh app: the refused host must get no connection to the role's database at all.
    let refused_body =
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"});
    let (status, _) = register_as(&app, "tok-other", refused_body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let opened = role_sessions(&db, &role).await;
    assert_eq!(opened, 0, "a refused request opened a connection");

    // Control: the allowed host does open one, so the count above would have seen it.
    let (status, v) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    assert!(role_sessions(&db, &role).await > 0);
    db.drop_db().await;
}

async fn role_sessions(db: &TestDb, role: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE usename::text = $1")
        .bind(role)
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_unscoped_connection_serves_every_host() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    let app = app_with(
        &db,
        j!({ "shared_ro": { "url": role_url(&db.url, &role, &pw) } }),
    )
    .await;
    for token in ["tok-levdex", "tok-other"] {
        let (status, v) = register_as(
            &app,
            token,
            j!({"source": "postgis", "connection": "shared_ro", "table": "public.live_wards"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{token}: {v}");
    }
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
    tile_function(
        &db,
        "tile_definer",
        "z int, x int, y int, query json",
        "SECURITY DEFINER",
    )
    .await;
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
    assert!(
        d["schema"]["function"]["signature"]
            .as_str()
            .unwrap()
            .contains("query json")
    );

    for (fname, what) in [
        ("tile_definer", "SECURITY DEFINER"),
        ("tile_wrong", "signature"),
        ("nope", "missing"),
    ] {
        let (status, v) = register(
            &app,
            j!({"source": "postgis", "connection": "levdex_ro", "function": format!("public.{fname}")}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{what}: {v}");
        if what == "SECURITY DEFINER" {
            assert!(
                v["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("SECURITY DEFINER")
            );
        }
    }
    db.drop_db().await;
}

/// Tile coordinates over the fixture wards (z 8, the same tile as the geo_data tests).
const TILE: &str = "8/154/128";

#[tokio::test]
async fn table_tiles_cache_headers_and_guarded_queries_run_on_the_connection() {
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
    let id = d["id"].as_str().unwrap().to_string();

    // Tiles: the connection's default max_age (30) is the cache age; the MVT has the live features.
    let (res, body) = send(
        &app,
        common::get_with_token(&format!("/v1/tiles/{id}/{TILE}"), "tok-levdex"),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert_eq!(res.headers()["cache-control"], "private, max-age=30");
    let mvt = gunzip(&body);
    assert!(has(&mvt, "Live one"), "tile carries the table's rows");
    let (res, body) = send(
        &app,
        common::get_with_token(&format!("/v1/tiles/{id}.json"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["cache-control"], "private, max-age=30");
    assert_eq!(json(&body)["vector_layers"][0]["id"], "live_wards");

    // A dataset max_age overrides the connection default.
    let (status, d2) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards", "max_age": 120}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d2}");
    assert_eq!(d2["max_age"], 120);
    let id2 = d2["id"].as_str().unwrap();
    let (res, _) = send(
        &app,
        common::get_with_token(&format!("/v1/tiles/{id2}/{TILE}"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.headers()["cache-control"], "private, max-age=120");

    // Guarded query: the registered table answers, through the dataset ID only.
    let (res, body) = send(
        &app,
        Request::builder()
            .method("POST")
            .uri("/v1/query")
            .header("authorization", "Bearer tok-levdex")
            .header("content-type", "application/json")
            .body(Body::from(
                j!({"sql": format!("SELECT ward_name FROM {id} ORDER BY id"), "format": "json"})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let rows = json(&body);
    assert_eq!(rows["row_count"], 3, "{rows}");
    assert_eq!(rows["rows"][0]["ward_name"], "Live one");

    // Not a registered dataset, and not a table name: both refused.
    for sql in [
        "SELECT * FROM ds_nope".to_string(),
        "SELECT * FROM public.live_wards".to_string(),
        format!("SELECT * FROM {id}, public.live_wards"),
    ] {
        let (res, body) = send(
            &app,
            Request::builder()
                .method("POST")
                .uri("/v1/query")
                .header("authorization", "Bearer tok-levdex")
                .header("content-type", "application/json")
                .body(Body::from(j!({"sql": sql, "format": "json"}).to_string()))
                .unwrap(),
        )
        .await;
        assert!(
            res.status().is_client_error(),
            "{sql}: {}",
            String::from_utf8_lossy(&body)
        );
    }

    // A tile function is served as tiles, never queried.
    db.drop_db().await;
}

#[tokio::test]
async fn function_tiles_are_served_and_not_queried() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    exec(
        &db.pool,
        "CREATE FUNCTION public.tile_live(z int, x int, y int, query json) RETURNS bytea LANGUAGE sql STABLE AS $$ \
           SELECT COALESCE(ST_AsMVT(q, 'live_fn', 4096, 'geom'), ''::bytea) FROM ( \
             SELECT ST_AsMVTGeom(ST_Transform(t.geom, 3857), ST_TileEnvelope($1, $2, $3), 4096, 64, true) AS geom, t.ward_name \
             FROM public.live_wards t \
             WHERE t.geom && ST_Transform(ST_TileEnvelope($1, $2, $3), 4326)) q \
           WHERE q.geom IS NOT NULL $$",
    )
    .await;
    let app = app_for(&db, &role_url(&db.url, &role, &pw)).await;
    let (status, d) = register(
        &app,
        j!({"source": "postgis", "connection": "levdex_ro", "function": "public.tile_live"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let id = d["id"].as_str().unwrap().to_string();

    let (res, body) = send(
        &app,
        common::get_with_token(&format!("/v1/tiles/{id}/{TILE}"), "tok-levdex"),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert_eq!(res.headers()["cache-control"], "private, max-age=30");
    let mvt = gunzip(&body);
    assert!(has(&mvt, "live_fn"), "the function's layer is in the tile");
    assert!(has(&mvt, "Live one"));

    let (res, _) = send(
        &app,
        common::get_with_token(&format!("/v1/tiles/{id}/1/0/0"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "an empty tile is 204");

    let (res, body) = send(
        &app,
        Request::builder()
            .method("POST")
            .uri("/v1/query")
            .header("authorization", "Bearer tok-levdex")
            .header("content-type", "application/json")
            .body(Body::from(
                j!({"sql": format!("SELECT * FROM {id}")}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let v = json(&body);
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("served as tiles, not queried"),
        "{v}"
    );
    db.drop_db().await;
}

#[tokio::test]
async fn connection_hosts_scope_registration() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    let url = role_url(&db.url, &role, &pw);
    let body = j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"});

    // Listed for levdex only: levdex registers, other gets the same answer as an unknown connection.
    let scoped = app_scoped(&db, &url, Some(j!(["levdex"]))).await;
    let (status, d) = register_as(&scoped, "tok-levdex", body.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let (status, refused) = register_as(&scoped, "tok-other", body.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    // Same wording as a connection that does not exist; only the name the caller sent differs.
    assert_eq!(
        refused["error"]["message"],
        "Connection \"levdex_ro\" is not configured on this server."
    );
    assert_eq!(refused["error"]["code"], "bad_request");
    assert!(!refused.to_string().contains("postgres://"), "{refused}");

    // No list: every host may register on the connection.
    let open = app_for(&db, &url).await;
    let (status, d) = register_as(&open, "tok-other", body).await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    assert_eq!(d["owner_host"], "other");
    db.drop_db().await;
}

/// A guarded query as `token`, returning the status and the raw body.
async fn query_as(app: &geo_server::app::Router, token: &str, sql: &str) -> (StatusCode, Vec<u8>) {
    let (res, bytes) = send(
        app,
        Request::builder()
            .method("POST")
            .uri("/v1/query")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(j!({"sql": sql, "format": "json"}).to_string()))
            .unwrap(),
    )
    .await;
    (res.status(), bytes)
}

#[tokio::test]
async fn a_tightened_scope_stops_earlier_registrations_at_use() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    let url = role_url(&db.url, &role, &pw);
    let open = app_for(&db, &url).await;
    let (status, d) = register(
        &open,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let id = d["id"].as_str().unwrap().to_string();

    let (res, _) = send(
        &open,
        common::get_with_token(&format!("/v1/tiles/{id}/{TILE}"), "tok-levdex"),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "before the scope is tightened"
    );

    // The operator now lists only `other`. levdex's dataset, registered earlier, is refused on
    // every path: tilejson, tile and query.
    let narrowed = app_scoped(&db, &url, Some(j!(["other"]))).await;
    let (res, bytes) = send(
        &narrowed,
        common::get_with_token(&format!("/v1/tiles/{id}.json"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE, "tilejson");
    common::assert_error_shape(&bytes, "unavailable");
    let (res, bytes) = send(
        &narrowed,
        common::get_with_token(&format!("/v1/tiles/{id}/{TILE}"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE, "tile");
    common::assert_error_shape(&bytes, "unavailable");
    let (status, bytes) = query_as(
        &narrowed,
        "tok-levdex",
        &format!("SELECT ward_name FROM {id}"),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "query");
    common::assert_error_shape(&bytes, "unavailable");
    db.drop_db().await;
}

#[tokio::test]
async fn a_granted_dataset_stays_servable_on_a_connection_scoped_to_its_owner() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    let url = role_url(&db.url, &role, &pw);
    let scoped = app_scoped(&db, &url, Some(j!(["levdex"]))).await;
    let (status, d) = register(
        &scoped,
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let id = d["id"].as_str().unwrap().to_string();
    // Shared with `other`: the owner (levdex) is in scope, so the grant keeps working.
    exec(
        &db.pool,
        &format!("INSERT INTO dataset_grants (dataset_id, host) VALUES ('{id}', 'other')"),
    )
    .await;

    let (res, _) = send(
        &scoped,
        common::get_with_token(&format!("/v1/tiles/{id}/{TILE}"), "tok-other"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK, "granted tiles");
    let (res, _) = send(
        &scoped,
        common::get_with_token(&format!("/v1/tiles/{id}.json"), "tok-other"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK, "granted tilejson");
    let (status, bytes) = query_as(
        &scoped,
        "tok-other",
        &format!("SELECT ward_name FROM {id} ORDER BY id"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    assert_eq!(json(&bytes)["row_count"], 3);
    db.drop_db().await;
}

#[tokio::test]
async fn a_mixed_owner_query_is_refused_when_one_owner_is_out_of_scope() {
    let db = TestDb::new().await;
    wards_table(&db).await;
    let (role, pw) = login_role(&db, "SELECT").await;
    // A second table, so the two datasets are two FROM items in one query.
    exec(
        &db.pool,
        "CREATE TABLE public.live_wards_b AS SELECT * FROM public.live_wards",
    )
    .await;
    exec(
        &db.pool,
        &format!("GRANT SELECT ON public.live_wards_b TO {role}"),
    )
    .await;
    let url = role_url(&db.url, &role, &pw);
    let open = app_for(&db, &url).await;
    let (status, d) = register_as(
        &open,
        "tok-levdex",
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let levdex_id = d["id"].as_str().unwrap().to_string();
    let (status, d) = register_as(
        &open,
        "tok-other",
        j!({"source": "postgis", "connection": "levdex_ro", "table": "public.live_wards_b"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let other_id = d["id"].as_str().unwrap().to_string();
    exec(
        &db.pool,
        &format!("INSERT INTO dataset_grants (dataset_id, host) VALUES ('{levdex_id}', 'other')"),
    )
    .await;
    let mixed = format!("SELECT count(*) AS n FROM {levdex_id}, {other_id}");

    // With the connection open, the mixed query runs.
    let (status, bytes) = query_as(&open, "tok-other", &mixed).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );

    // Scope the connection to `other`: the mixed query is refused as a whole, while a query over
    // `other`'s own dataset still answers.
    let scoped = app_scoped(&db, &url, Some(j!(["other"]))).await;
    let (status, bytes) = query_as(&scoped, "tok-other", &mixed).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "mixed");
    common::assert_error_shape(&bytes, "unavailable");
    let (status, bytes) = query_as(
        &scoped,
        "tok-other",
        &format!("SELECT ward_name FROM {other_id}"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    db.drop_db().await;
}
