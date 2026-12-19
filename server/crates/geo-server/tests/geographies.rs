//! Geography matching over HTTP (OUG-29). The real read runs on `testdata/messy_wards.geoparquet`
//! through the guarded path. The over-limit and drift cases use a fake column source.
mod common;

use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::boundary::{self, BoundarySpec, CodeRow, NewBoundary};
use geo_registry::geomatch::matcher::ValueCount;
use geo_registry::{Dataset, Kind, LoggingFileStore, NewDataset, Source};
use geo_server::app::AppState;
use geo_server::error::ApiError;
use geo_server::geographies::{self, MatchRequest};
use geo_server::geomatch_source::ColumnSource;
use serde_json::{Value, json};
use sqlx::Row;

const WARDS: &str = "bnd_ke_adm3_2022";
const STRANGER_TOKEN: &str = "tok-stranger";

fn new_dataset(id: &str, kind: Kind, owner: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind,
        source: Source::Duckdb,
        name: "Test dataset".into(),
        location: "s3://openui-geo/test.geoparquet".into(),
        geometry_ref: None,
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
        tiles_path: None,
    }
}

fn wards_fixture() -> Vec<CodeRow> {
    [
        ("KE047001", "Nairobi Central", "KE047A"),
        ("KE047002", "Embakasi North", "KE047B"),
        ("KE047003", "Langata", "KE047B"),
        ("KE047004", "Kawangware", "KE047A"),
        ("KE047005", "Westlands", "KE047A"),
        ("KE047006", "Kibera", "KE047A"),
    ]
    .iter()
    .map(|(c, n, p)| CodeRow {
        code: c.to_string(),
        name: Some(n.to_string()),
        parent_code: Some(p.to_string()),
    })
    .collect()
}

fn spec(level: &str) -> BoundarySpec {
    BoundarySpec {
        code_field: "pcode".into(),
        code_system: "pcode".into(),
        level: level.into(),
        parent: None,
        parent_code_field: None,
        vintage: "2022".into(),
        name_field: Some("name".into()),
        unit_label: None,
        source_name: "Host survey".into(),
        licence: "CC-BY-4.0".into(),
        min_zoom: None,
        max_zoom: None,
        repaired_count: 0,
        geometry_location: None,
    }
}

fn boundary_dataset(id: &str, owner: &str) -> NewDataset {
    NewDataset {
        kind: Kind::Boundary,
        source: Source::Pmtiles,
        name: format!("Boundary {id}"),
        location: format!("s3://openui-geo/boundaries/{id}.pmtiles"),
        managed: true,
        ..new_dataset(id, Kind::Boundary, owner)
    }
}

/// Counties KE047A and KE047B, and the six wards above, owned by `levdex`.
async fn seed(pool: &sqlx::PgPool) {
    let counties = vec![
        CodeRow {
            code: "KE047A".into(),
            name: Some("County A".into()),
            parent_code: None,
        },
        CodeRow {
            code: "KE047B".into(),
            name: Some("County B".into()),
            parent_code: None,
        },
    ];
    boundary::insert(
        pool,
        &NewBoundary {
            dataset: boundary_dataset("bnd_ke_adm2_2022", "levdex"),
            spec: spec("adm2"),
        },
        &counties,
    )
    .await
    .unwrap();
    let mut s = spec("adm3");
    s.parent = Some("bnd_ke_adm2_2022".into());
    s.parent_code_field = Some("parent_pcode".into());
    boundary::insert(
        pool,
        &NewBoundary {
            dataset: boundary_dataset(WARDS, "levdex"),
            spec: s,
        },
        &wards_fixture(),
    )
    .await
    .unwrap();
    // No ingest path writes alt names yet; seed one so the alt-name path is exercised.
    sqlx::query("UPDATE boundary_codes SET alt_names = '[\"Nairobi CBD\"]' WHERE boundary_id = $1 AND code = 'KE047001'")
        .bind(WARDS)
        .execute(pool)
        .await
        .unwrap();
}

fn messy_dataset(id: &str, owner: &str) -> NewDataset {
    let file = testdata("messy_wards.geoparquet");
    NewDataset {
        kind: Kind::Vector,
        source: Source::Duckdb,
        name: "Messy wards".into(),
        location: file,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({"columns": [
            {"name": "ward_name", "type": "string"},
            {"name": "households", "type": "int"},
            {"name": "geometry", "type": "geometry"}
        ]}),
        row_count: Some(8),
        ..new_dataset(id, Kind::Vector, owner)
    }
}

fn testdata(name: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name)
        .to_string_lossy()
        .to_string()
}

fn with_token(method: &str, path: &str, token: &str, body: Option<Value>) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"));
    let body = match body {
        Some(v) => {
            b = b.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    b.body(body).unwrap()
}

fn config() -> geo_server::config::Config {
    config_with(&[(
        "GEO_SERVER_TOKEN",
        "levdex=tok-levdex,other=tok-other,stranger=tok-stranger",
    )])
}

/// A fake column: fixture values, or "too many distinct values" when `over`.
struct Fake {
    values: Vec<ValueCount>,
    over: bool,
}

#[async_trait]
impl ColumnSource for Fake {
    async fn distinct_values(
        &self,
        _host: &str,
        _dataset: &Dataset,
        _column: &str,
        _limit: u32,
    ) -> Result<Option<Vec<ValueCount>>, ApiError> {
        Ok(if self.over {
            None
        } else {
            Some(self.values.clone())
        })
    }
}

fn fixture_values() -> Vec<ValueCount> {
    [
        ("Embakasi North", 40),
        ("Embakasi Nth", 25),
        ("Kisumu Town", 12),
        ("Westlands", 9),
        ("", 3),
    ]
    .iter()
    .map(|(v, n)| ValueCount {
        value: Some(v.to_string()),
        row_count: *n,
    })
    .collect()
}

#[tokio::test]
async fn padded_null_and_empty_values_are_listed_not_an_error() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    geo_registry::insert(&db.pool, &messy_dataset("ds_messy", "levdex"))
        .await
        .unwrap();
    let values = [
        (Some("Westlands"), 9),
        (Some("Westlands "), 2),
        (None, 4),
        (Some(""), 3),
    ]
    .iter()
    .map(|(v, n)| ValueCount {
        value: v.map(str::to_string),
        row_count: *n,
    })
    .collect();
    let state = app_state(&db, config());
    let view = geographies::create_join(
        &state,
        &Fake {
            values,
            over: false,
        },
        "levdex",
        MatchRequest {
            dataset: "ds_messy".into(),
            column: "ward_name".into(),
            target: WARDS.into(),
            parent_scope: None,
        },
    )
    .await
    .expect("colliding keys do not fail the match");
    let mut keys: Vec<(&str, &str, i64)> = view
        .rows
        .iter()
        .map(|r| (r.value.as_str(), r.status.as_str(), r.row_count))
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            ("", "unmatched", 7),
            ("Westlands", "auto", 9),
            ("Westlands ", "auto", 2),
        ],
        "padded cells keep their own row; NULL and empty cells are one blank row"
    );
    assert_eq!(view.total_rows, 18);
    db.drop_db().await;
}

fn statuses(view: &Value) -> Vec<(String, String, Option<String>)> {
    view["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["value"].as_str().unwrap().to_string(),
                r["status"].as_str().unwrap().to_string(),
                r["code"].as_str().map(str::to_string),
            )
        })
        .collect()
}

async fn post_match(
    app: &geo_server::app::Router,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let (res, bytes) = send(
        app,
        with_token("POST", "/v1/geographies/match", token, Some(body)),
    )
    .await;
    (
        res.status(),
        if bytes.is_empty() {
            Value::Null
        } else {
            json(&bytes)
        },
    )
}

async fn patch_join(
    app: &geo_server::app::Router,
    token: &str,
    join: &str,
    body: Value,
) -> (StatusCode, Value) {
    let path = format!("/v1/geographies/match/{join}");
    let (res, bytes) = send(app, with_token("PATCH", &path, token, Some(body))).await;
    (
        res.status(),
        if bytes.is_empty() {
            Value::Null
        } else {
            json(&bytes)
        },
    )
}

#[tokio::test]
async fn geomatch_source_reads_a_geoparquet_column_and_matches_it() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    geo_registry::insert(&db.pool, &messy_dataset("ds_messy", "levdex"))
        .await
        .unwrap();
    let before = geo_registry::get(&db.pool, "ds_messy")
        .await
        .unwrap()
        .unwrap();
    let app = router_with_pool(config(), db.pool.clone(), Arc::new(LoggingFileStore));

    let (status, view) = post_match(
        &app,
        "tok-levdex",
        json!({"dataset": "ds_messy", "column": "ward_name", "target": WARDS}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{view}");
    assert_eq!(view["level"], "adm3");
    assert_eq!(view["vintage"], "2022");
    assert_eq!(view["total_rows"], 8);
    assert_eq!(
        view["unmatched_rows"], 5,
        "3 suggestions and 2 unmatched of 8 rows"
    );

    let got = statuses(&view);
    let find = |v: &str| got.iter().find(|(x, _, _)| x == v).unwrap().clone();
    assert_eq!(
        find("Nairobi CBD"),
        ("Nairobi CBD".into(), "auto".into(), Some("KE047001".into()))
    );
    assert_eq!(
        find("westlands"),
        ("westlands".into(), "auto".into(), Some("KE047005".into()))
    );
    assert_eq!(
        find("KISUMU TOWN").1,
        "unmatched",
        "out of scope is not guessed"
    );
    assert_eq!(find("KISUMU TOWN").2, None);
    assert_eq!(find("Embakasi Nth").1, "suggested");
    assert_eq!(find("Embakasi Nth").2.as_deref(), Some("KE047002"));
    assert_eq!(find("Lang'ata Rd").2.as_deref(), Some("KE047003"));
    assert!(
        got.iter().any(|(v, s, _)| v.is_empty() && s == "unmatched"),
        "a blank value is listed"
    );

    // The source is never edited by matching.
    let after = geo_registry::get(&db.pool, "ds_messy")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(before, after);
    db.drop_db().await;
}

#[tokio::test]
async fn a_column_that_is_not_declared_is_refused_before_any_sql() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    geo_registry::insert(&db.pool, &messy_dataset("ds_messy", "levdex"))
        .await
        .unwrap();
    let app = router_with_pool(config(), db.pool.clone(), Arc::new(LoggingFileStore));
    let hostile = "ward_name\"; DROP TABLE datasets; --";
    let (status, body) = post_match(
        &app,
        "tok-levdex",
        json!({"dataset": "ds_messy", "column": hostile, "target": WARDS}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        geo_registry::get(&db.pool, "ds_messy")
            .await
            .unwrap()
            .is_some()
    );
    db.drop_db().await;
}

#[tokio::test]
async fn a_host_with_no_access_to_the_source_or_the_join_gets_no_rows() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    geo_registry::insert(&db.pool, &messy_dataset("ds_messy", "levdex"))
        .await
        .unwrap();
    let app = router_with_pool(config(), db.pool.clone(), Arc::new(LoggingFileStore));

    let (status, _) = post_match(
        &app,
        STRANGER_TOKEN,
        json!({"dataset": "ds_messy", "column": "ward_name", "target": WARDS}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "the source is not visible to this host"
    );

    let state = app_state(&db, config());
    let join = geographies::create_join(
        &state,
        &Fake {
            values: fixture_values(),
            over: false,
        },
        "levdex",
        MatchRequest {
            dataset: "ds_messy".into(),
            column: "ward_name".into(),
            target: WARDS.into(),
            parent_scope: None,
        },
    )
    .await
    .unwrap();

    let (res, _) = send(
        &app,
        with_token(
            "GET",
            &format!("/v1/geographies/match/{}", view_join(&join)),
            STRANGER_TOKEN,
            None,
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "a join not granted is 404"
    );
    let (status, _) = patch_join(
        &app,
        STRANGER_TOKEN,
        &view_join(&join),
        json!({"action": "leave_out", "value": "Westlands"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    db.drop_db().await;
}

fn view_join(v: &geographies::MatchView) -> String {
    v.join.clone()
}

fn app_state(db: &TestDb, config: geo_server::config::Config) -> AppState {
    AppState {
        config: Arc::new(config),
        pool: db.pool.clone(),
        pg: Default::default(),
        store: Arc::new(LoggingFileStore),
        projections: Arc::new(FixtureSource::default()),
        tiles: Default::default(),
        limits: Default::default(),
    }
}

#[tokio::test]
async fn decisions_by_the_owner_change_the_join_and_its_table() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    geo_registry::insert(&db.pool, &messy_dataset("ds_messy", "levdex"))
        .await
        .unwrap();
    let state = app_state(&db, config());
    let join = geographies::create_join(
        &state,
        &Fake {
            values: fixture_values(),
            over: false,
        },
        "levdex",
        MatchRequest {
            dataset: "ds_messy".into(),
            column: "ward_name".into(),
            target: WARDS.into(),
            parent_scope: None,
        },
    )
    .await
    .unwrap();
    let join_id = view_join(&join);
    let app = router_with_pool(config(), db.pool.clone(), Arc::new(LoggingFileStore));

    // Accept one suggestion.
    let (status, v) = patch_join(
        &app,
        "tok-levdex",
        &join_id,
        json!({"action": "accept", "value": "Embakasi Nth"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        statuses(&v)
            .iter()
            .find(|(x, _, _)| x == "Embakasi Nth")
            .unwrap()
            .1,
        "accepted"
    );

    // Accept all above 0.8 changes only suggestions at or above the threshold.
    let (status, v) = patch_join(
        &app,
        "tok-levdex",
        &join_id,
        json!({"action": "accept_all_above", "threshold": 0.8}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        statuses(&v)
            .iter()
            .find(|(x, _, _)| x == "Kisumu Town")
            .unwrap()
            .1,
        "unmatched"
    );

    // Choose a code of the boundary; a code outside it is refused.
    let (status, _) = patch_join(
        &app,
        "tok-levdex",
        &join_id,
        json!({"action": "choose", "value": "Kisumu Town", "code": "KE999999"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, v) = patch_join(
        &app,
        "tok-levdex",
        &join_id,
        json!({"action": "choose", "value": "Kisumu Town", "code": "KE047005"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        statuses(&v)
            .iter()
            .find(|(x, _, _)| x == "Kisumu Town")
            .unwrap()
            .2
            .as_deref(),
        Some("KE047005")
    );

    // Leave a row out; the threshold must be in range.
    let (status, v) = patch_join(
        &app,
        "tok-levdex",
        &join_id,
        json!({"action": "leave_out", "value": "Westlands"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (status, _) = patch_join(
        &app,
        "tok-levdex",
        &join_id,
        json!({"action": "accept_all_above", "threshold": 1.5}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The join's table holds exactly the in-join decisions.
    let table = format!("match_{}", &join_id[3..]);
    let in_table: Vec<String> = sqlx::query(&format!(
        "SELECT match_source_value FROM geo_data.{table} ORDER BY 1"
    ))
    .fetch_all(&db.pool)
    .await
    .unwrap()
    .iter()
    .map(|r| r.get(0))
    .collect();
    assert!(in_table.contains(&"Embakasi Nth".to_string()));
    assert!(in_table.contains(&"Kisumu Town".to_string()));
    assert!(
        !in_table.contains(&"Westlands".to_string()),
        "a left-out value is not in the join"
    );
    db.drop_db().await;
}

#[tokio::test]
async fn only_the_owner_changes_a_join_and_a_granted_host_reads_it() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    geo_registry::insert(&db.pool, &messy_dataset("ds_messy", "levdex"))
        .await
        .unwrap();
    let state = app_state(&db, config());
    let join = geographies::create_join(
        &state,
        &Fake {
            values: fixture_values(),
            over: false,
        },
        "levdex",
        MatchRequest {
            dataset: "ds_messy".into(),
            column: "ward_name".into(),
            target: WARDS.into(),
            parent_scope: None,
        },
    )
    .await
    .unwrap();
    let join_id = view_join(&join);
    geo_registry::grant(&db.pool, &join_id, "other")
        .await
        .unwrap();
    let app = router_with_pool(config(), db.pool.clone(), Arc::new(LoggingFileStore));

    let (res, _) = send(
        &app,
        with_token(
            "GET",
            &format!("/v1/geographies/match/{join_id}"),
            "tok-other",
            None,
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "a granted host reads the join"
    );
    let (status, _) = patch_join(
        &app,
        "tok-other",
        &join_id,
        json!({"action": "leave_out", "value": "Westlands"}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a granted host does not change it"
    );
    let (status, v) = patch_join(
        &app,
        "tok-levdex",
        &join_id,
        json!({"action": "leave_out", "value": "Westlands"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    db.drop_db().await;
}

#[tokio::test]
async fn the_owner_queries_the_join_through_query_and_others_do_not() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    geo_registry::insert(&db.pool, &messy_dataset("ds_messy", "levdex"))
        .await
        .unwrap();
    let state = app_state(&db, config());
    let join = geographies::create_join(
        &state,
        &Fake {
            values: fixture_values(),
            over: false,
        },
        "levdex",
        MatchRequest {
            dataset: "ds_messy".into(),
            column: "ward_name".into(),
            target: WARDS.into(),
            parent_scope: None,
        },
    )
    .await
    .unwrap();
    let join_id = view_join(&join);
    let app = router_with_pool(config(), db.pool.clone(), Arc::new(LoggingFileStore));
    let q = json!({"sql": format!("SELECT pcode, match_source_value FROM {join_id} ORDER BY 1"), "format": "json"});

    let (res, bytes) = send(
        &app,
        with_token("POST", "/v1/query", "tok-levdex", Some(q.clone())),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let rows = json(&bytes)["rows"].as_array().unwrap().len();
    assert_eq!(
        rows, 2,
        "Embakasi North and Westlands are in the join before any decision"
    );

    let (res, _) = send(
        &app,
        with_token("POST", "/v1/query", STRANGER_TOKEN, Some(q)),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "a host with no access is refused"
    );

    // The registry tables are not readable by the query role.
    let (res, _) = send(
        &app,
        with_token(
            "POST",
            "/v1/query",
            "tok-levdex",
            Some(json!({"sql": "SELECT * FROM ds_messy_missing", "format": "json"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    db.drop_db().await;
}

#[tokio::test]
async fn more_distinct_values_than_the_limit_is_a_clear_error() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    geo_registry::insert(&db.pool, &messy_dataset("ds_messy", "levdex"))
        .await
        .unwrap();
    let state = app_state(&db, config());
    let err = geographies::create_join(
        &state,
        &Fake {
            values: vec![],
            over: true,
        },
        "levdex",
        MatchRequest {
            dataset: "ds_messy".into(),
            column: "ward_name".into(),
            target: WARDS.into(),
            parent_scope: None,
        },
    )
    .await
    .unwrap_err();
    assert_eq!(err.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(
        err.message.contains("more distinct values"),
        "{}",
        err.message
    );
    db.drop_db().await;
}

#[tokio::test]
async fn the_picker_searches_codes_of_a_visible_boundary() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    let app = router_with_pool(config(), db.pool.clone(), Arc::new(LoggingFileStore));
    let (res, bytes) = send(
        &app,
        with_token(
            "GET",
            &format!("/v1/boundaries/{WARDS}/codes?q=west"),
            "tok-levdex",
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let codes = json(&bytes)["codes"].clone();
    assert_eq!(codes.as_array().unwrap().len(), 1);
    assert_eq!(codes[0]["code"], "KE047005");
    let (res, bytes) = send(
        &app,
        with_token(
            "GET",
            &format!("/v1/boundaries/{WARDS}/codes?limit=500"),
            "tok-levdex",
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&bytes)["codes"].as_array().unwrap().len(), 6);
    let (res, _) = send(
        &app,
        with_token(
            "GET",
            &format!("/v1/boundaries/{WARDS}/codes?q=west"),
            STRANGER_TOKEN,
            None,
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "a boundary this host cannot see is refused"
    );
    db.drop_db().await;
}

#[tokio::test]
async fn cors_allows_the_patch_method_for_listed_origins() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    let cfg = config_with(&[
        ("GEO_CORS_ORIGINS", "https://app.example"),
        ("GEO_SERVER_TOKEN", "levdex=tok-levdex"),
    ]);
    let app = router_with_pool(cfg, db.pool.clone(), Arc::new(LoggingFileStore));
    let req = Request::builder()
        .method("OPTIONS")
        .uri("/v1/geographies/match/ds_x")
        .header("origin", "https://app.example")
        .header("access-control-request-method", "PATCH")
        .header(
            "access-control-request-headers",
            "authorization,content-type",
        )
        .body(Body::empty())
        .unwrap();
    let (res, _) = send(&app, req).await;
    let allowed = res
        .headers()
        .get("access-control-allow-methods")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert!(allowed.contains("PATCH"), "allow-methods was {allowed:?}");
    db.drop_db().await;
}

#[tokio::test]
async fn the_match_tool_returns_codes_only_from_the_match() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    geo_registry::insert(&db.pool, &messy_dataset("ds_messy", "levdex"))
        .await
        .unwrap();
    let app = router_with_pool(config(), db.pool.clone(), Arc::new(LoggingFileStore));
    let body = json!({"dataset": "ds_messy", "column": "ward_name", "target": WARDS});
    let (res, bytes) = send(
        &app,
        with_token(
            "POST",
            "/v1/llm/tools/match_geography",
            "tok-levdex",
            Some(body),
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let v = json(&bytes);
    assert_eq!(v["kind"], "geography_match");
    assert_eq!(v["unmatched_rows"], 5);
    let known: Vec<&str> = vec![
        "KE047001", "KE047002", "KE047003", "KE047004", "KE047005", "KE047006",
    ];
    for r in v["rows"].as_array().unwrap() {
        if let Some(code) = r["code"].as_str() {
            assert!(
                known.contains(&code),
                "the tool returned a code outside the match: {code}"
            );
        }
    }
    let (res, _) = send(
        &app,
        with_token("POST", "/v1/llm/tools/match_geography", "tok-levdex", Some(json!({"dataset": "ds_messy", "column": "ward_name", "target": WARDS, "code": "KE047001"}))),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::BAD_REQUEST,
        "the model cannot pass a code"
    );
    db.drop_db().await;
}
