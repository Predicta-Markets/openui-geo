//! Request-time fetches of PMTiles sources registered by URL (OUG-19). A registered `http(s)`
//! location is read again on every tile request, so the address check and the redirect policy are
//! tested on the serving path, not only at registration.
mod common;

use axum::body::Body;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::any;
use common::*;
use geo_registry::{Kind, NewDataset, Source};
use serde_json::json;
use tokio::net::TcpListener;

fn fixture_path() -> std::path::PathBuf {
    std::fs::canonicalize(format!(
        "{}/../../../testdata/wards_sample.pmtiles",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n`, as inclusive `(start, end)` within `total` bytes.
fn parse_range(v: &str, total: usize) -> Option<(usize, usize)> {
    let spec = v.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let last = total.checked_sub(1)?;
    if a.is_empty() {
        let n: usize = b.parse().ok()?;
        return Some((total.saturating_sub(n), last));
    }
    let start: usize = a.parse().ok()?;
    let end = if b.is_empty() {
        last
    } else {
        b.parse::<usize>().ok()?.min(last)
    };
    (start <= end).then_some((start, end))
}

/// The fixture as a plain object store serves it: HEAD, and GET with or without a byte range.
fn serve(bytes: &[u8], method: &Method, headers: &HeaderMap) -> Response {
    let total = bytes.len();
    let mut res = Response::builder().header(header::ACCEPT_RANGES, "bytes");
    if method == Method::HEAD {
        return res
            .header(header::CONTENT_LENGTH, total)
            .status(StatusCode::OK)
            .body(Body::empty())
            .unwrap();
    }
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| parse_range(v, total));
    match range {
        Some((start, end)) => {
            res = res.status(StatusCode::PARTIAL_CONTENT).header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{total}"),
            );
            res.header(header::CONTENT_LENGTH, end - start + 1)
                .body(Body::from(bytes[start..=end].to_vec()))
                .unwrap()
        }
        None => res
            .header(header::CONTENT_LENGTH, total)
            .status(StatusCode::OK)
            .body(Body::from(bytes.to_vec()))
            .unwrap(),
    }
}

/// A local HTTP server: `/wards.pmtiles` is the fixture, `/redirect.pmtiles` redirects to it.
/// Returns the base URL, `http://127.0.0.1:<port>`.
async fn fixture_server() -> String {
    fixture_server_counted().await.0
}

/// As `fixture_server`, and also counts every request that reaches `/wards.pmtiles`, the redirect
/// target. A redirect that was not followed leaves the count at 0.
async fn fixture_server_counted() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let bytes = std::sync::Arc::new(std::fs::read(fixture_path()).unwrap());
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let target = format!("{base}/wards.pmtiles");
    let counter = hits.clone();
    let app = axum::Router::new()
        .route(
            "/wards.pmtiles",
            any(move |method: Method, headers: HeaderMap| {
                let bytes = bytes.clone();
                let counter = counter.clone();
                async move {
                    counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    serve(&bytes, &method, &headers)
                }
            }),
        )
        .route(
            "/redirect.pmtiles",
            any(move || {
                let target = target.clone();
                async move {
                    Response::builder()
                        .status(StatusCode::FOUND)
                        .header(header::LOCATION, target)
                        .body(Body::empty())
                        .unwrap()
                }
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, hits)
}

fn pmtiles(id: &str, location: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind: Kind::Vector,
        source: Source::Pmtiles,
        name: "Nairobi wards".into(),
        location: location.into(),
        geometry_ref: None,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({"columns": []}),
        provenance: json!({}),
        owner_host: "levdex".into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: Some(12),
        extent: Some(vec![36.65, -1.40, 36.95, -1.20]),
        stats: None,
        tiles_path: None,
    }
}

/// `base` is the fixture server; its address is listed in `GEO_ALLOW_PRIVATE_SOURCES` only when
/// `allow_fixture` is set. The literal private and metadata hosts are on the prefix list in every
/// case, so only the address check can refuse them.
async fn app_with(base: &str, allow_fixture: bool) -> (TestDb, axum::Router) {
    let db = TestDb::new().await;
    for (id, location) in [
        ("ds_private", "http://10.0.0.1/x.pmtiles".to_string()),
        (
            "ds_metadata",
            "http://169.254.169.254/x.pmtiles".to_string(),
        ),
        ("ds_fixture", format!("{base}/wards.pmtiles")),
        ("ds_redirect", format!("{base}/redirect.pmtiles")),
    ] {
        geo_registry::insert(&db.pool, &pmtiles(id, &location))
            .await
            .unwrap();
    }
    let host = base.trim_start_matches("http://");
    let prefixes = format!("http://10.0.0.1/,http://169.254.169.254/,{base}/");
    let mut pairs = vec![
        ("GEO_ALLOWED_SOURCE_PREFIXES", prefixes.as_str()),
        ("GEO_PUBLIC_URL", "http://geo.test"),
    ];
    if allow_fixture {
        pairs.push(("GEO_ALLOW_PRIVATE_SOURCES", host));
    }
    let cfg = config_with(&pairs);
    let app = router_with_pool(
        cfg,
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    (db, app)
}

#[tokio::test]
async fn private_and_metadata_pmtiles_sources_are_never_read() {
    let base = fixture_server().await;
    let (db, app) = app_with(&base, false).await;
    for id in ["ds_private", "ds_metadata"] {
        for path in [
            format!("/v1/tiles/{id}.json"),
            format!("/v1/tiles/{id}/8/154/128"),
        ] {
            let (res, body) = send(&app, get_with_token(&path, "tok-levdex")).await;
            assert_ne!(res.status(), StatusCode::OK, "{path}");
            // The response names neither the stored location nor the address.
            let text = String::from_utf8_lossy(&body);
            assert!(
                !text.contains("10.0.0.1")
                    && !text.contains("169.254")
                    && !text.contains("x.pmtiles"),
                "{path}: {text}"
            );
        }
    }
    db.drop_db().await;
}

#[tokio::test]
async fn a_host_on_the_private_sources_list_opens_and_serves_tiles() {
    let base = fixture_server().await;
    let (db, app) = app_with(&base, true).await;
    let (res, body) = send(
        &app,
        get_with_token("/v1/tiles/ds_fixture.json", "tok-levdex"),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let (res, _) = send(
        &app,
        get_with_token("/v1/tiles/ds_fixture/8/154/128", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-encoding"], "gzip");
    db.drop_db().await;
}

#[tokio::test]
async fn redirects_are_not_followed_for_pmtiles_sources() {
    let (base, target_hits) = fixture_server_counted().await;
    // The fixture is listed, so the redirect would reach an allowed host. It must still not be
    // followed: the source answers with a redirect, which is an error, and the target is never
    // requested.
    let (db, app) = app_with(&base, true).await;
    let (res, _) = send(
        &app,
        get_with_token("/v1/tiles/ds_redirect.json", "tok-levdex"),
    )
    .await;
    assert_ne!(res.status(), StatusCode::OK);
    assert_eq!(
        target_hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "the redirect target was requested"
    );
    db.drop_db().await;
}

#[test]
fn range_parsing_covers_the_forms_the_reader_sends() {
    assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
    assert_eq!(parse_range("bytes=990-", 1000), Some((990, 999)));
    assert_eq!(parse_range("bytes=-10", 1000), Some((990, 999)));
    assert_eq!(parse_range("bytes=5-2000", 1000), Some((5, 999)));
    assert_eq!(parse_range("bytes=9-3", 1000), None);
    assert_eq!(parse_range("items=0-1", 1000), None);
}
