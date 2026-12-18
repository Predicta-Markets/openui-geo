//! Raster tile routes through geo-server, against a fake sidecar that records what it receives.
mod common;

use std::sync::{Arc, Mutex};

use axum::Router as AxumRouter;
use axum::body::Body;
use axum::extract::State;
use axum::http::{Response, StatusCode, Uri};
use axum::routing::any;
use common::*;
use geo_registry::{Kind, NewDataset, Source};
use serde_json::json;

const LOCATION: &str = "/data/secret-location/rainfall_sample.tif";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake-png-bytes";
const PUBLIC: &str = "https://geo.example.test";

struct Fake {
    seen: Mutex<Vec<Uri>>,
    status: u16,
    content_type: Option<&'static str>,
    location: Option<&'static str>,
    body: Vec<u8>,
}

async fn fake_handler(State(fake): State<Arc<Fake>>, uri: Uri) -> Response<Body> {
    fake.seen.lock().unwrap().push(uri);
    let mut res = Response::builder().status(fake.status);
    if let Some(ct) = fake.content_type {
        res = res.header("content-type", ct);
    }
    if let Some(loc) = fake.location {
        res = res.header("location", loc);
    }
    res.body(Body::from(fake.body.clone())).unwrap()
}

/// Bind a fake sidecar on a random local port. Its body can name its own address.
async fn bind_fake() -> (String, tokio::net::TcpListener) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    (format!("http://{addr}"), listener)
}

fn serve_fake(
    listener: tokio::net::TcpListener,
    status: u16,
    content_type: Option<&'static str>,
    location: Option<&'static str>,
    body: Vec<u8>,
) -> Arc<Fake> {
    let fake = Arc::new(Fake {
        seen: Mutex::new(vec![]),
        status,
        content_type,
        location,
        body,
    });
    let app = AxumRouter::new()
        .fallback(any(fake_handler))
        .with_state(fake.clone());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    fake
}

/// A fake sidecar with a fixed answer. Returns its base URL and the recorder.
async fn fake_sidecar(
    status: u16,
    content_type: Option<&'static str>,
    location: Option<&'static str>,
    body: &[u8],
) -> (String, Arc<Fake>) {
    let (base, listener) = bind_fake().await;
    (
        base,
        serve_fake(listener, status, content_type, location, body.to_vec()),
    )
}

fn raster(id: &str, owner: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind: Kind::Raster,
        source: Source::Titiler,
        name: "Rainfall".into(),
        location: LOCATION.into(),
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

async fn setup(
    raster_url: Option<&str>,
    public_url: Option<&str>,
) -> (TestDb, geo_server::app::Router) {
    let db = TestDb::new().await;
    geo_registry::insert(&db.pool, &raster("ds_r", "levdex"))
        .await
        .unwrap();
    geo_registry::insert(&db.pool, &raster("ds_other", "other"))
        .await
        .unwrap();
    let mut vector = raster("ds_v", "levdex");
    vector.kind = Kind::Vector;
    vector.source = Source::Duckdb;
    vector.location = "s3://openui-geo/wards.geoparquet".into();
    geo_registry::insert(&db.pool, &vector).await.unwrap();

    let mut extra: Vec<(&str, &str)> = vec![];
    if let Some(url) = raster_url {
        extra.push(("GEO_RASTER_URL", url));
    }
    if let Some(url) = public_url {
        extra.push(("GEO_PUBLIC_URL", url));
    }
    let app = router_with_pool(
        config_with(&extra),
        db.pool.clone(),
        Arc::new(geo_registry::LoggingFileStore),
    );
    (db, app)
}

fn query_of(uri: &Uri) -> Vec<(String, String)> {
    form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

async fn get_tile(
    app: &geo_server::app::Router,
    path: &str,
) -> (StatusCode, Vec<u8>, Option<String>) {
    let req = get_with_token(path, "tok-levdex");
    let (res, body) = send(app, req).await;
    let ct = res
        .headers()
        .get("content-type")
        .map(|v| v.to_str().unwrap().to_string());
    (res.status(), body, ct)
}

#[tokio::test]
async fn tile_reaches_sidecar_with_fixed_query_and_passes_bytes_through() {
    let (base, fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    let (status, body, ct) =
        get_tile(&app, "/v1/tiles/ds_r/0/0/0?colormap=blues&rescale=0,100").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ct.as_deref(), Some("image/png"));
    assert_eq!(body, PNG);

    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path(), "/cog/tiles/WebMercatorQuad/0/0/0");
    assert_eq!(
        query_of(&seen[0]),
        pairs(&[
            ("url", LOCATION),
            ("colormap_name", "blues"),
            ("rescale", "0,100")
        ])
    );
    db.drop_db().await;
}

#[tokio::test]
async fn client_url_is_rejected_and_never_sent() {
    let (base, fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    let (status, body, _) = get_tile(
        &app,
        "/v1/tiles/ds_r/0/0/0?url=http%3A%2F%2Fevil.example%2Fx.tif",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");
    assert!(fake.seen.lock().unwrap().is_empty());
    db.drop_db().await;
}

#[tokio::test]
async fn unknown_and_duplicate_params_are_rejected_and_never_sent() {
    let (base, fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    for path in [
        "/v1/tiles/ds_r/0/0/0?colormap=blues&colormap=viridis",
        "/v1/tiles/ds_r/0/0/0?format=jpg",
        "/v1/tiles/ds_r/0/0/0?colormap=%7B%220%22%3A%5B0%2C0%2C0%5D%7D",
    ] {
        let (status, body, _) = get_tile(&app, path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        assert_error_shape(&body, "bad_request");
    }
    assert!(fake.seen.lock().unwrap().is_empty());
    db.drop_db().await;
}

#[tokio::test]
async fn bad_expression_is_rejected_and_never_sent() {
    let (base, fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    let (status, _, _) = get_tile(&app, "/v1/tiles/ds_r/0/0/0?expression=__import__('os')").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = get_tile(&app, "/v1/tiles/ds_r/0/0/0?expression=b1%20**%202").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(fake.seen.lock().unwrap().is_empty());
    db.drop_db().await;
}

#[tokio::test]
async fn bad_tile_coordinates_are_rejected_and_never_sent() {
    let (base, fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    for path in [
        "/v1/tiles/ds_r/1/2/0",
        "/v1/tiles/ds_r/25/0/0",
        "/v1/tiles/ds_r/0/0/-1",
    ] {
        let (status, body, _) = get_tile(&app, path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        assert_error_shape(&body, "bad_request");
    }
    assert!(fake.seen.lock().unwrap().is_empty());
    db.drop_db().await;
}

#[tokio::test]
async fn ungranted_host_gets_403_and_missing_dataset_gets_404() {
    let (base, fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    let (status, body, _) = get_tile(&app, "/v1/tiles/ds_other/0/0/0").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_error_shape(&body, "forbidden");
    let (status, body, _) = get_tile(&app, "/v1/tiles/ds_missing/0/0/0").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_error_shape(&body, "not_found");
    assert!(
        fake.seen
            .lock()
            .unwrap()
            .iter()
            .all(|u| !u.path().contains("ds_other"))
    );
    db.drop_db().await;
}

#[tokio::test]
async fn non_raster_kind_never_reaches_the_sidecar() {
    let (base, fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    // A DuckDB vector dataset goes to the vector tile path, which has no tiles for it.
    let (status, body, _) = get_tile(&app, "/v1/tiles/ds_v/0/0/0").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_error_shape(&body, "not_found");
    assert!(fake.seen.lock().unwrap().is_empty());
    db.drop_db().await;
}

#[tokio::test]
async fn sidecar_redirect_is_not_followed_and_its_body_is_dropped() {
    let (base, fake) = fake_sidecar(
        302,
        None,
        Some("http://evil.example/steal"),
        b"leaked /data/secret-location",
    )
    .await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    let (status, body, _) = get_tile(&app, "/v1/tiles/ds_r/0/0/0").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_error_shape(&body, "upstream_error");
    let text = String::from_utf8_lossy(&body);
    assert!(
        !text.contains("secret-location") && !text.contains("evil.example"),
        "{text}"
    );
    assert_eq!(
        fake.seen.lock().unwrap().len(),
        1,
        "the redirect was not followed"
    );
    db.drop_db().await;
}

#[tokio::test]
async fn sidecar_client_and_server_errors_become_502_without_its_body() {
    for status in [404u16, 500] {
        let (base, _fake) = fake_sidecar(
            status,
            Some("text/plain"),
            None,
            b"/data/secret-location failed",
        )
        .await;
        let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
        let (code, body, _) = get_tile(&app, "/v1/tiles/ds_r/0/0/0").await;
        assert_eq!(code, StatusCode::BAD_GATEWAY, "{status}");
        assert_error_shape(&body, "upstream_error");
        let text = String::from_utf8_lossy(&body);
        assert!(
            !text.contains("secret-location") && !text.contains("failed"),
            "{text}"
        );
        db.drop_db().await;
    }
}

#[tokio::test]
async fn sidecar_down_gives_503() {
    let (db, app) = setup(Some("http://127.0.0.1:1"), Some(PUBLIC)).await;
    let (status, body, _) = get_tile(&app, "/v1/tiles/ds_r/0/0/0").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_error_shape(&body, "unavailable");
    let text = String::from_utf8_lossy(&body);
    assert!(!text.contains("127.0.0.1"), "{text}");
    db.drop_db().await;
}

#[tokio::test]
async fn tile_routes_need_a_token() {
    let (base, _fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    let (res, body) = send(&app, get("/v1/tiles/ds_r/0/0/0")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_error_shape(&body, "unauthorized");
    let (res, _) = send(&app, get("/v1/tiles/ds_r.json")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    db.drop_db().await;
}

#[tokio::test]
async fn tilejson_is_rebuilt_and_hides_sidecar_and_location() {
    let (base, listener) = bind_fake().await;
    let body = json!({
        "tilejson": "2.2.0",
        "name": "rainfall",
        "tiles": [format!("{base}/cog/tiles/WebMercatorQuad/{{z}}/{{x}}/{{y}}.png?url={LOCATION}")],
        "bounds": [36.0, -1.5, 37.0, -1.0],
        "minzoom": 8,
        "maxzoom": 12,
        "center": [36.5, -1.25, 8],
        "url": LOCATION,
        "attribution": "fake"
    })
    .to_string();
    let fake = serve_fake(
        listener,
        200,
        Some("application/json"),
        None,
        body.into_bytes(),
    );
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;

    let (res, bytes) = send(
        &app,
        get_with_token(
            "/v1/tiles/ds_r.json?colormap=blues&rescale=0,100",
            "tok-levdex",
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let text = String::from_utf8_lossy(&bytes).to_string();
    assert!(
        !text.contains(base.trim_start_matches("http://")),
        "sidecar address leaked: {text}"
    );
    assert!(!text.contains("secret-location"), "location leaked: {text}");
    assert!(!text.contains("/data/"), "location leaked: {text}");

    let v = json(&bytes);
    let keys: std::collections::BTreeSet<&str> =
        v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "bounds", "center", "maxzoom", "minzoom", "tilejson", "tiles"
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(v["minzoom"], 8);
    assert_eq!(v["maxzoom"], 12);
    let tiles = v["tiles"][0].as_str().unwrap();
    assert!(
        tiles.starts_with("https://geo.example.test/v1/tiles/ds_r/{z}/{x}/{y}?"),
        "{tiles}"
    );
    let qs = tiles.split_once('?').unwrap().1;
    assert_eq!(
        form_urlencoded::parse(qs.as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect::<Vec<_>>(),
        pairs(&[("colormap", "blues"), ("rescale", "0,100")])
    );

    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(seen[0].path(), "/cog/WebMercatorQuad/tilejson.json");
    assert_eq!(
        query_of(&seen[0]),
        pairs(&[
            ("url", LOCATION),
            ("colormap_name", "blues"),
            ("rescale", "0,100")
        ])
    );
    db.drop_db().await;
}

#[tokio::test]
async fn tilejson_without_public_url_is_503_and_tiles_still_work() {
    let (base, _fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), None).await;
    let (res, bytes) = send(&app, get_with_token("/v1/tiles/ds_r.json", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    let v = json(&bytes);
    assert_eq!(v["error"]["code"], "unavailable");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("GEO_PUBLIC_URL")
    );

    let (status, body, ct) = get_tile(&app, "/v1/tiles/ds_r/0/0/0").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ct.as_deref(), Some("image/png"));
    assert_eq!(body, PNG);
    db.drop_db().await;
}

#[tokio::test]
async fn tilejson_sidecar_failure_is_502() {
    let (base, _fake) =
        fake_sidecar(500, Some("text/plain"), None, b"boom /data/secret-location").await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    let (res, bytes) = send(&app, get_with_token("/v1/tiles/ds_r.json", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    assert_error_shape(&bytes, "upstream_error");
    assert!(!String::from_utf8_lossy(&bytes).contains("secret-location"));
    db.drop_db().await;
}

#[tokio::test]
async fn health_reports_sidecar_up_or_down_without_its_address() {
    let (base, _fake) = fake_sidecar(200, Some("application/json"), None, b"{}").await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    let (res, bytes) = send(&app, get("/health")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&bytes)["raster"], "up");

    let (db2, app2) = setup(Some("http://127.0.0.1:1"), Some(PUBLIC)).await;
    let (res, bytes) = send(&app2, get("/health")).await;
    assert_eq!(res.status(), StatusCode::OK, "a down sidecar is not fatal");
    let v = json(&bytes);
    assert_eq!(v["raster"], "down");
    assert_eq!(v["status"], "ok");
    assert!(!String::from_utf8_lossy(&bytes).contains("127.0.0.1"));
    db.drop_db().await;
    db2.drop_db().await;
}

/// A raster stored at a private or metadata address is refused before the sidecar is asked to read
/// it: 422 with no location in the body, and the sidecar receives no request (OUG-19).
#[tokio::test]
async fn private_raster_sources_are_refused_before_the_sidecar_is_called() {
    let (base, fake) = fake_sidecar(200, Some("image/png"), None, PNG).await;
    let (db, app) = setup(Some(&base), Some(PUBLIC)).await;
    for (id, location) in [
        ("ds_priv", "http://10.0.0.1/secret-location/rainfall.tif"),
        (
            "ds_meta",
            "https://169.254.169.254/secret-location/rainfall.tif",
        ),
    ] {
        let mut ds = raster(id, "levdex");
        ds.location = location.into();
        geo_registry::insert(&db.pool, &ds).await.unwrap();
        for path in [
            format!("/v1/tiles/{id}/0/0/0"),
            format!("/v1/tiles/{id}.json"),
        ] {
            let (status, body, _) = get_tile(&app, &path).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}");
            assert_error_shape(&body, "source_private_address");
            let text = String::from_utf8_lossy(&body);
            assert!(
                !text.contains("10.0.0.1")
                    && !text.contains("169.254")
                    && !text.contains("secret-location"),
                "{path}: {text}"
            );
        }
    }
    assert!(
        fake.seen.lock().unwrap().is_empty(),
        "the sidecar must receive no request for a private source"
    );
    db.drop_db().await;
}
