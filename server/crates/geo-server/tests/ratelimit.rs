//! Per-host rate limits over the real router (OUG-19). The bucket arithmetic is unit-tested in
//! `src/ratelimit.rs`; these tests check what a host sees: a 429 with `Retry-After`, one bucket per
//! host, tiles on their own bucket, and `/health` exempt. Limits are off unless configured.
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_server::app::Router;

const A: &str = "tok-levdex";
const B: &str = "tok-other";

fn get(path: &str, token: Option<&str>) -> Request<Body> {
    let mut b = Request::builder().method("GET").uri(path);
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    b.body(Body::empty()).unwrap()
}

async fn status_of(app: &Router, req: Request<Body>) -> StatusCode {
    send(app, req).await.0.status()
}

#[tokio::test]
async fn limits_are_off_by_default() {
    let db = TestDb::new().await;
    let app = router_with_pool(
        config_with(&[]),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    for _ in 0..30 {
        assert_eq!(
            status_of(&app, get("/v1/datasets", Some(A))).await,
            StatusCode::OK
        );
    }
    db.drop_db().await;
}

#[tokio::test]
async fn a_host_past_its_api_limit_gets_429_with_retry_after() {
    let db = TestDb::new().await;
    let app = router_with_pool(
        config_with(&[("GEO_RATE_LIMIT_RPM", "2")]),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    assert_eq!(
        status_of(&app, get("/v1/datasets", Some(A))).await,
        StatusCode::OK
    );
    assert_eq!(
        status_of(&app, get("/v1/datasets", Some(A))).await,
        StatusCode::OK
    );

    let (res, body) = send(&app, get("/v1/datasets", Some(A))).await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry: u64 = res
        .headers()
        .get("retry-after")
        .expect("a 429 names the wait")
        .to_str()
        .unwrap()
        .parse()
        .expect("Retry-After is whole seconds");
    assert!(retry >= 1, "{retry}");
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["error"]["code"], "rate_limited", "{v}");
    db.drop_db().await;
}

#[tokio::test]
async fn hosts_have_their_own_buckets() {
    let db = TestDb::new().await;
    let app = router_with_pool(
        config_with(&[("GEO_RATE_LIMIT_RPM", "1")]),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    assert_eq!(
        status_of(&app, get("/v1/datasets", Some(A))).await,
        StatusCode::OK
    );
    assert_eq!(
        status_of(&app, get("/v1/datasets", Some(A))).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Host B was not charged for A's requests.
    assert_eq!(
        status_of(&app, get("/v1/datasets", Some(B))).await,
        StatusCode::OK
    );
    db.drop_db().await;
}

#[tokio::test]
async fn tiles_use_their_own_bucket_and_do_not_spend_the_api_budget() {
    let db = TestDb::new().await;
    let app = router_with_pool(
        config_with(&[
            ("GEO_RATE_LIMIT_RPM", "2"),
            ("GEO_RATE_LIMIT_TILE_RPM", "2"),
        ]),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    // Two tile requests use the tile bucket (the dataset is missing, so they answer 404 — the
    // limiter sits before the handler, so the status is what the bucket let through).
    for _ in 0..2 {
        let s = status_of(&app, get("/v1/tiles/missing.json", Some(A))).await;
        assert_ne!(s, StatusCode::TOO_MANY_REQUESTS);
    }
    assert_eq!(
        status_of(&app, get("/v1/tiles/missing.json", Some(A))).await,
        StatusCode::TOO_MANY_REQUESTS,
        "the third tile request is refused"
    );
    // The API bucket is untouched by those tile requests: both API requests still pass.
    assert_eq!(
        status_of(&app, get("/v1/datasets", Some(A))).await,
        StatusCode::OK
    );
    assert_eq!(
        status_of(&app, get("/v1/datasets", Some(A))).await,
        StatusCode::OK
    );
    db.drop_db().await;
}

#[tokio::test]
async fn health_is_exempt_from_the_limit() {
    let db = TestDb::new().await;
    let app = router_with_pool(
        config_with(&[("GEO_RATE_LIMIT_RPM", "1")]),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    for _ in 0..5 {
        assert_eq!(status_of(&app, get("/health", None)).await, StatusCode::OK);
    }
    db.drop_db().await;
}
