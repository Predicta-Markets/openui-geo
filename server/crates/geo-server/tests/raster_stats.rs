//! Zonal statistics through geo-server, against a fake sidecar that records what it receives.
//! The fake returns a real GeoParquet (a fixture), so the result really is converted to tiles
//! and stored in the test S3.
mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Router as AxumRouter;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{Request, Response, StatusCode};
use axum::routing::any;
use common::*;
use geo_registry::boundary::{self, BoundarySpec, CodeRow, NewBoundary};
use geo_registry::boundary_register::zones_location;
use geo_registry::{FileStore, Kind, NewDataset, RegistryError, S3FileStore, Source};
use geo_server::app::Router;
use object_store::ObjectStore;
use object_store::path::Path as ObjectPath;
use serde_json::{Value, json};

const RASTER_LOCATION: &str = "s3://openui-geo/rasters/rain.tif";
const ZONES_LOCATION: &str = "s3://openui-geo/zones/wards.geoparquet";
const PUBLIC: &str = "https://geo.example.test";
const SUMMARY: &str = "x-geo-raster-summary";

fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name)
}

/// A fake sidecar: records every request body, answers with a fixed status, body and summary.
struct Fake {
    status: Mutex<u16>,
    body: Mutex<Vec<u8>>,
    summary: Mutex<Option<String>>,
    seen: Mutex<Vec<Value>>,
}

impl Fake {
    fn answer(&self, status: u16, body: Vec<u8>, summary: Option<String>) {
        *self.status.lock().unwrap() = status;
        *self.body.lock().unwrap() = body;
        *self.summary.lock().unwrap() = summary;
    }
    fn calls(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
    fn last(&self) -> Value {
        self.seen.lock().unwrap().last().cloned().expect("a call")
    }
}

async fn handler(State(fake): State<Arc<Fake>>, body: Bytes) -> Response<Body> {
    fake.seen
        .lock()
        .unwrap()
        .push(serde_json::from_slice(&body).unwrap_or(Value::Null));
    let status = *fake.status.lock().unwrap();
    let mut res = Response::builder()
        .status(status)
        .header("content-type", "application/vnd.apache.parquet");
    if let Some(s) = fake.summary.lock().unwrap().clone() {
        res = res.header(SUMMARY, s);
    }
    res.body(Body::from(fake.body.lock().unwrap().clone()))
        .unwrap()
}

async fn fake_sidecar() -> (String, Arc<Fake>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let fake = Arc::new(Fake {
        status: Mutex::new(200),
        body: Mutex::new(vec![]),
        summary: Mutex::new(None),
        seen: Mutex::new(vec![]),
    });
    let app = AxumRouter::new()
        .fallback(any(handler))
        .with_state(fake.clone());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}"), fake)
}

/// The fixture's GeoParquet, as the sidecar would return it (zone code, one stat, geometry).
fn stats_file() -> Vec<u8> {
    std::fs::read(testdata("nairobi_wards_sample.geoparquet")).unwrap()
}

fn summary(zones: u64, columns: &[&str]) -> String {
    json!({"zone_count": zones, "code_field": "pcode", "columns": columns}).to_string()
}

fn vector_dataset(id: &str, owner: &str, location: &str, source: Source) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind: Kind::Vector,
        source,
        name: format!("Layer {id}"),
        location: location.into(),
        tiles_path: None,
        geometry_ref: None,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({"columns": [
            {"name": "pcode", "type": "VARCHAR"},
            {"name": "ward_name", "type": "VARCHAR"},
            {"name": "geometry", "type": "geometry"}
        ]}),
        provenance: json!({}),
        owner_host: owner.into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: Some(12),
        extent: Some(vec![36.6, -1.4, 37.0, -1.1]),
        stats: None,
    }
}

struct Env {
    db: TestDb,
    app: Router,
    fake: Arc<Fake>,
    store: Arc<S3FileStore>,
    boundary: String,
    sidecar_url: String,
}

async fn env() -> Env {
    let db = TestDb::new().await;
    let (sidecar, fake) = fake_sidecar().await;
    let sidecar_url = sidecar.clone();
    let u = unique();
    let pool = &db.pool;
    let mut raster = vector_dataset("ds_rain", "levdex", RASTER_LOCATION, Source::Titiler);
    raster.kind = Kind::Raster;
    raster.schema = json!({});
    raster.name = "Rainfall".into();
    geo_registry::insert(pool, &raster).await.unwrap();
    let mut other = vector_dataset("ds_other_rain", "other", RASTER_LOCATION, Source::Titiler);
    other.kind = Kind::Raster;
    geo_registry::insert(pool, &other).await.unwrap();

    geo_registry::insert(
        pool,
        &vector_dataset("ds_zones", "levdex", ZONES_LOCATION, Source::Duckdb),
    )
    .await
    .unwrap();
    geo_registry::insert(
        pool,
        &vector_dataset(
            "ds_pmtiles",
            "levdex",
            "s3://openui-geo/zones/wards.pmtiles",
            Source::Pmtiles,
        ),
    )
    .await
    .unwrap();
    let mut no_code = vector_dataset(
        "ds_no_code",
        "levdex",
        "s3://openui-geo/zones/nocode.geoparquet",
        Source::Duckdb,
    );
    no_code.schema = json!({"columns": [{"name": "ward_no", "type": "BIGINT"}]});
    geo_registry::insert(pool, &no_code).await.unwrap();
    let mut big = vector_dataset(
        "ds_big",
        "levdex",
        "s3://openui-geo/zones/big.geoparquet",
        Source::Duckdb,
    );
    big.row_count = Some(6000);
    geo_registry::insert(pool, &big).await.unwrap();

    // A boundary, as registered: its tiles, and its zone file beside them.
    let boundary_id = format!("bnd_ke_{u}_adm3_2022");
    let location = format!("s3://openui-geo/boundaries/{boundary_id}-abc123.pmtiles");
    let nb = NewBoundary {
        dataset: NewDataset {
            kind: Kind::Boundary,
            source: Source::Pmtiles,
            location,
            managed: true,
            row_count: Some(12),
            ..vector_dataset(&boundary_id, "levdex", "", Source::Pmtiles)
        },
        spec: BoundarySpec {
            code_field: "pcode".into(),
            code_system: "pcode".into(),
            level: "adm3".into(),
            parent: None,
            parent_code_field: None,
            vintage: "2022".into(),
            name_field: Some("ward_name".into()),
            unit_label: None,
            source_name: "Synthetic".into(),
            licence: "CC0".into(),
            min_zoom: None,
            max_zoom: None,
            repaired_count: 0,
            geometry_location: None,
        },
    };
    let codes = vec![CodeRow {
        code: "KE047A01".into(),
        name: None,
        parent_code: None,
    }];
    boundary::insert(pool, &nb, &codes).await.unwrap();

    let config = config_with(&[("GEO_RASTER_URL", &sidecar_url), ("GEO_PUBLIC_URL", PUBLIC)]);
    let store = Arc::new(s3_store(&config));
    ensure_bucket(&config, "openui-geo").await;
    let app = router_with_pool(config, db.pool.clone(), store.clone());
    Env {
        db,
        app,
        fake,
        store,
        boundary: boundary_id,
        sidecar_url,
    }
}

impl Env {
    async fn stats(&self, id: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method("POST")
            .uri(format!("/v1/raster/{id}/stats"))
            .header("authorization", "Bearer tok-levdex")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let (res, bytes) = send(&self.app, req).await;
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            json(&bytes)
        };
        (res.status(), value)
    }

    async fn finish(self) {
        self.db.drop_db().await;
    }
}

fn vector_body(zone_field: Option<&str>) -> Value {
    let mut body = json!({"zones": "ds_zones", "stats": ["mean"]});
    if let Some(f) = zone_field {
        body["zone_field"] = json!(f);
    }
    body
}

#[tokio::test]
async fn statistics_register_a_table_keyed_by_the_code_field_and_render_through_tilejson() {
    let env = env().await;
    env.fake.answer(
        200,
        stats_file(),
        Some(summary(12, &["pcode", "mean", "geometry"])),
    );

    let (status, body) = env.stats("ds_rain", vector_body(None)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("ds_"), "{id}");
    assert_eq!(body["summary"]["row_count"], 12);
    assert_eq!(body["summary"]["zone_field"], "pcode");
    assert_eq!(body["summary"]["columns"], json!(["pcode", "mean"]));

    // What the sidecar was asked: the stored locations, the field and the statistics only.
    assert_eq!(
        env.fake.last(),
        json!({
            "raster": RASTER_LOCATION,
            "zones": ZONES_LOCATION,
            "zone_field": "pcode",
            "stats": ["mean"],
            "band": 1,
        })
    );

    let d = geo_registry::get(&env.db.pool, &id).await.unwrap().unwrap();
    assert_eq!(d.kind, Kind::Table);
    assert_eq!(d.source, Source::Duckdb);
    assert!(d.managed);
    assert!(d.location.ends_with("/stats.parquet"), "{}", d.location);
    assert!(d.tiles_path.as_deref().unwrap().ends_with("/tiles.pmtiles"));
    assert_eq!(d.geometry_ref, None, "a vector zones source has no join");
    assert_eq!(d.row_count, Some(12));
    assert!(d.expires_at.is_some());
    assert!(
        d.location
            .contains(&format!("/{}{id}/", geo_registry::MANAGED_PREFIX)),
        "{}",
        d.location
    );

    // The result renders: TileJSON is served from its tiles, not 404.
    let (res, bytes) = send(
        &env.app,
        get_with_token(&format!("/v1/tiles/{id}.json"), "tok-levdex"),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let tilejson = json(&bytes);
    // The template carries a signed query for this host; the path is the result's.
    assert!(
        tilejson["tiles"][0]
            .as_str()
            .unwrap()
            .starts_with(&format!("{PUBLIC}/v1/tiles/{id}/{{z}}/{{x}}/{{y}}?")),
        "{tilejson}"
    );
    assert!(!String::from_utf8_lossy(&bytes).contains("s3://"));

    // Removing the result removes its files.
    let (res, _) = send(
        &env.app,
        request("DELETE", &format!("/v1/datasets/{id}"), "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    env.finish().await;
}

#[tokio::test]
async fn boundary_zones_use_the_zone_file_and_join_on_the_code_field() {
    let env = env().await;
    env.fake.answer(
        200,
        stats_file(),
        Some(summary(12, &["pcode", "mean", "geometry"])),
    );
    let body = json!({"zones": env.boundary, "stats": ["mean"]});

    let (status, res_body) = env.stats("ds_rain", body.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{res_body}");
    let zones = env.fake.last()["zones"].as_str().unwrap().to_string();
    assert!(zones.ends_with(".zones.parquet"), "{zones}");
    assert_eq!(
        zones,
        zones_location(&format!(
            "s3://openui-geo/boundaries/{}-abc123.pmtiles",
            env.boundary
        ))
        .unwrap()
    );
    assert_eq!(env.fake.last()["zone_field"], "pcode");

    let id = res_body["id"].as_str().unwrap();
    let d = geo_registry::get(&env.db.pool, id).await.unwrap().unwrap();
    assert_eq!(
        d.geometry_ref,
        Some(json!({"boundary": env.boundary, "join_key": "pcode"}))
    );
    env.finish().await;
}

#[tokio::test]
async fn a_boundary_zone_field_other_than_its_code_field_is_400() {
    let env = env().await;
    let body = json!({"zones": env.boundary, "stats": ["mean"], "zone_field": "ward_name"});
    let (status, res_body) = env.stats("ds_rain", body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{res_body}");
    assert_eq!(env.fake.calls(), 0);
    env.finish().await;
}

#[tokio::test]
async fn sidecar_errors_become_our_errors_without_its_text() {
    let env = env().await;
    let leaky = b"{\"detail\": \"/secret/raster/rain.tif at http://rustfs:9000\"}".to_vec();
    let cases = [
        (413, StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
        (400, StatusCode::BAD_REQUEST, "bad_request"),
        (504, StatusCode::GATEWAY_TIMEOUT, "timeout"),
        (500, StatusCode::BAD_GATEWAY, "upstream_error"),
    ];
    for (sidecar_status, want, code) in cases {
        env.fake.answer(sidecar_status, leaky.clone(), None);
        let (status, body) = env.stats("ds_rain", vector_body(None)).await;
        assert_eq!(status, want, "sidecar {sidecar_status}: {body}");
        assert_eq!(body["error"]["code"], code, "{body}");
        let text = body.to_string();
        assert!(
            !text.contains("secret") && !text.contains("http") && !text.contains("rustfs"),
            "{text}"
        );
    }
    env.finish().await;
}

#[tokio::test]
async fn only_an_unreadable_zone_file_asks_for_the_boundary_again() {
    let env = env().await;
    let detail = |d: &str| json!({ "detail": d }).to_string().into_bytes();
    let boundary_body = json!({"zones": env.boundary, "stats": ["mean"]});

    env.fake
        .answer(400, detail("Zones file cannot be read."), None);
    let (status, body) = env.stats("ds_rain", boundary_body.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("register it again"),
        "{body}"
    );

    // Any other refusal, such as a raster in another CRS, keeps the general message.
    env.fake
        .answer(400, detail("Raster must be in EPSG:4326."), None);
    let (status, body) = env.stats("ds_rain", boundary_body.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        !body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("register"),
        "{body}"
    );

    // A sidecar that cannot reach stored zones is a service fault, not the caller's.
    for d in [
        "S3 zones are not configured on this sidecar.",
        "Source is not under an allowed prefix.",
    ] {
        env.fake.answer(400, detail(d), None);
        let (status, body) = env.stats("ds_rain", boundary_body.clone()).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{d}: {body}");
        assert_eq!(body["error"]["code"], "upstream_error", "{body}");
        assert!(!body.to_string().contains("S3 zones"), "{body}");
    }
    env.finish().await;
}

#[tokio::test]
async fn oversized_zones_are_413_before_the_sidecar_is_called() {
    let env = env().await;
    let (status, body) = env
        .stats(
            "ds_rain",
            json!({"zones": "ds_big", "stats": ["mean"], "zone_field": "pcode"}),
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    assert_eq!(body["error"]["code"], "payload_too_large");
    assert_eq!(env.fake.calls(), 0);
    env.finish().await;
}

#[tokio::test]
async fn bad_requests_and_refused_sources_never_reach_the_sidecar() {
    let env = env().await;
    let cases: Vec<(&str, Value, StatusCode)> = vec![
        (
            "ds_rain",
            json!({"zones": "ds_zones", "stats": []}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_zones", "stats": ["median"]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_zones", "stats": ["mean", "mean"]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_zones", "stats": ["mean"], "band": 0}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_zones", "stats": ["mean"], "url": "/etc/passwd"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_zones", "stats": ["mean"], "zone_field": "mean"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_zones", "stats": ["mean"], "zone_field": "geometry"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "", "stats": ["mean"]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_zones", "stats": ["mean"], "zone_field": "nope"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_no_code", "stats": ["mean"]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_pmtiles", "stats": ["mean"]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_zones",
            json!({"zones": "ds_zones", "stats": ["mean"]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_missing", "stats": ["mean"]}),
            StatusCode::NOT_FOUND,
        ),
        (
            "ds_other_rain",
            json!({"zones": "ds_zones", "stats": ["mean"]}),
            StatusCode::FORBIDDEN,
        ),
        (
            "ds_rain",
            json!({"zones": "ds_other_rain", "stats": ["mean"]}),
            StatusCode::FORBIDDEN,
        ),
    ];
    for (raster, body, want) in cases {
        let (status, res) = env.stats(raster, body.clone()).await;
        assert_eq!(status, want, "{body}: {res}");
    }
    assert_eq!(
        env.fake.calls(),
        0,
        "refused requests must not reach the sidecar"
    );
    env.finish().await;
}

#[tokio::test]
async fn a_layer_without_a_code_column_takes_a_named_zone_field() {
    let env = env().await;
    env.fake.answer(
        200,
        stats_file(),
        Some(summary(12, &["ward_no", "mean", "geometry"])),
    );
    let (status, res) = env
        .stats(
            "ds_rain",
            json!({"zones": "ds_no_code", "stats": ["mean"], "zone_field": "ward_no"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    assert_eq!(res["summary"]["zone_field"], "ward_no");
    assert_eq!(env.fake.last()["zone_field"], "ward_no");
    env.finish().await;
}

#[tokio::test]
async fn a_failed_registration_removes_every_file_it_wrote() {
    let env = env().await;
    env.fake.answer(
        200,
        stats_file(),
        Some(summary(12, &["pcode", "mean", "geometry"])),
    );
    // Refuse the insert of a statistics table, after both files are stored.
    sqlx::query(
        "CREATE FUNCTION refuse_stats_insert() RETURNS trigger AS $$ BEGIN \
         IF NEW.kind = 'table' AND NEW.source = 'duckdb' THEN RAISE EXCEPTION 'refused by test'; END IF; \
         RETURN NEW; END $$ LANGUAGE plpgsql",
    )
    .execute(&env.db.pool)
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER refuse_stats_insert BEFORE INSERT ON datasets \
         FOR EACH ROW EXECUTE FUNCTION refuse_stats_insert()",
    )
    .execute(&env.db.pool)
    .await
    .unwrap();

    let recorder = Arc::new(Recorder {
        inner: S3FileStore::new(env.store.settings().clone()).unwrap(),
        written: Mutex::new(vec![]),
    });
    let config = config_with(&[
        ("GEO_RASTER_URL", &env.sidecar_url),
        ("GEO_PUBLIC_URL", PUBLIC),
    ]);
    let app = router_with_pool(config, env.db.pool.clone(), recorder.clone());
    let req = Request::builder()
        .method("POST")
        .uri("/v1/raster/ds_rain/stats")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "application/json")
        .body(Body::from(vector_body(None).to_string()))
        .unwrap();
    let (res, _) = send(&app, req).await;
    assert_ne!(res.status(), StatusCode::CREATED);

    let written = recorder.written.lock().unwrap().clone();
    assert_eq!(
        written.len(),
        2,
        "the statistics file and its tiles were written"
    );
    let client = geo_registry::s3::client(env.store.settings(), "openui-geo").unwrap();
    for location in written {
        let (_, key) = geo_registry::s3::split_s3_url(&location).unwrap();
        let head = client.head(&ObjectPath::from(key)).await;
        assert!(
            matches!(head, Err(object_store::Error::NotFound { .. })),
            "{location} must be removed"
        );
    }
    env.finish().await;
}

/// Delegates to the test's S3 store and records every file it is asked to store.
struct Recorder {
    inner: S3FileStore,
    written: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl FileStore for Recorder {
    async fn remove(&self, dataset: &geo_registry::Dataset) -> Result<(), String> {
        self.inner.remove(dataset).await
    }
    async fn put(&self, key: &str, path: &Path) -> Result<String, RegistryError> {
        self.inner.put(key, path).await
    }
    async fn remove_location(&self, location: &str) -> Result<(), RegistryError> {
        self.inner.remove_location(location).await
    }
    async fn put_file(&self, key: &str, path: &Path) -> Result<String, String> {
        let location = self.inner.put_file(key, path).await?;
        self.written.lock().unwrap().push(location.clone());
        Ok(location)
    }
    async fn remove_locations(&self, locations: &[String]) -> Result<(), String> {
        self.inner.remove_locations(locations).await
    }
}

#[tokio::test]
async fn the_agent_tool_returns_the_saved_dataset_and_no_rows_or_geometry() {
    let env = env().await;
    env.fake.answer(
        200,
        stats_file(),
        Some(summary(12, &["pcode", "mean", "geometry"])),
    );
    let req = Request::builder()
        .method("POST")
        .uri("/v1/llm/tools/raster_stats")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"raster": "ds_rain", "zones": "ds_zones", "stats": ["mean", "count"]})
                .to_string(),
        ))
        .unwrap();
    let (res, bytes) = send(&env.app, req).await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let result = json(&bytes);
    assert_eq!(result["kind"], "dataset");
    let id = result["dataset_id"].as_str().unwrap();
    assert!(id.starts_with("ds_"));
    assert_eq!(result["row_count"], 12);
    assert_eq!(result["columns"], json!(["pcode", "mean"]));
    let text = String::from_utf8_lossy(&bytes).to_string();
    assert!(
        !text.contains("rows") && !text.contains("geometry\":"),
        "{text}"
    );
    assert!(result["summary"].as_str().unwrap().contains(id));
    assert_eq!(env.fake.last()["stats"], json!(["mean", "count"]));

    // Arguments are checked before anything runs, and an unknown field is refused.
    let req = Request::builder()
        .method("POST")
        .uri("/v1/llm/tools/raster_stats")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"raster": "ds_rain", "zones": "ds_zones", "stats": ["mean"], "rows": 5})
                .to_string(),
        ))
        .unwrap();
    let (res, bytes) = send(&env.app, req).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&bytes, "bad_request");
    assert_eq!(
        env.fake.calls(),
        1,
        "the refused call must not reach the sidecar"
    );
    env.finish().await;
}

#[tokio::test]
async fn private_raster_and_zone_sources_are_refused_before_the_sidecar_is_called() {
    let env = env().await;
    let mut raster = vector_dataset(
        "ds_priv_rain",
        "levdex",
        "http://10.0.0.1/secret-location/rain.tif",
        Source::Titiler,
    );
    raster.kind = Kind::Raster;
    raster.schema = json!({});
    geo_registry::insert(&env.db.pool, &raster).await.unwrap();
    geo_registry::insert(
        &env.db.pool,
        &vector_dataset(
            "ds_priv_zones",
            "levdex",
            "https://169.254.169.254/secret-location/wards.geoparquet",
            Source::Duckdb,
        ),
    )
    .await
    .unwrap();
    for (id, zones) in [("ds_priv_rain", "ds_zones"), ("ds_rain", "ds_priv_zones")] {
        let (status, body) = env
            .stats(id, json!({"zones": zones, "stats": ["mean"]}))
            .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{id} {zones}: {body}"
        );
        assert_eq!(body["error"]["code"], "source_private_address", "{body}");
        let text = body.to_string();
        assert!(!text.contains("secret-location"), "{text}");
    }
    assert_eq!(
        env.fake.calls(),
        0,
        "refused sources must not reach the sidecar"
    );
    env.finish().await;
}
