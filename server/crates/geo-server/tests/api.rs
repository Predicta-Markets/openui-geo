mod common;
use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;

#[tokio::test]
async fn health_is_open_and_ok() {
    let (res, body) = send(&router(), get("/health")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&body)["status"], "ok");
}

#[tokio::test]
async fn health_is_503_in_error_shape_when_db_is_down() {
    let cfg = config_with(&[("GEO_DATABASE_URL", "postgres://geo:geo@127.0.0.1:1/geo")]);
    let (res, body) = send(&router_with(cfg), get("/health")).await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_error_shape(&body, "unavailable");
}

#[tokio::test]
async fn version_reports_package_version() {
    let (res, body) = send(&router(), get_with_token("/v1/version", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = json(&body);
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    assert!(v["git_sha"].as_str().is_some_and(|s| !s.is_empty()));
}

#[tokio::test]
async fn unknown_path_and_wrong_method_use_error_shape() {
    let (res, body) = send(&router(), get("/nope")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_error_shape(&body, "not_found");

    let req = Request::builder()
        .method("POST")
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let (res, body) = send(&router(), req).await;
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_error_shape(&body, "method_not_allowed");
    assert!(res.headers().contains_key("allow"));
}

#[tokio::test]
async fn request_id_is_echoed_or_generated() {
    let req = Request::builder()
        .uri("/health")
        .header("x-request-id", "abc-123")
        .body(Body::empty())
        .unwrap();
    let (res, _) = send(&router(), req).await;
    assert_eq!(res.headers()["x-request-id"], "abc-123");

    let (res, _) = send(&router(), get("/health")).await;
    let id = res.headers()["x-request-id"].to_str().unwrap();
    assert!(uuid::Uuid::parse_str(id).is_ok());

    let req = Request::builder()
        .uri("/health")
        .header("x-request-id", "bad id!")
        .body(Body::empty())
        .unwrap();
    let (res, _) = send(&router(), req).await;
    assert_ne!(res.headers()["x-request-id"], "bad id!");
}

#[derive(Clone, Default)]
struct Buf(Arc<Mutex<Vec<u8>>>);
impl Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buf {
    type Writer = Buf;
    fn make_writer(&'a self) -> Buf {
        self.clone()
    }
}

#[tokio::test]
async fn logs_never_contain_tokens_or_headers() {
    let buf = Buf::default();
    // Global, not scoped: other tests in this binary run requests in parallel, and a scoped
    // subscriber loses the race with their cached "no subscriber" span callsites.
    tracing::subscriber::set_global_default(geo_server::telemetry::subscriber_with_writer(
        buf.clone(),
    ))
    .expect("only this test sets the global subscriber");
    let app = router();
    send(&app, get_with_token("/v1/version?secret=qq", "tok-levdex")).await;
    send(&app, get_with_token("/v1/version", "wrong-token-xyz")).await;
    let logs = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("request finished"), "{logs}");
    assert!(
        logs.contains("\"host\":\"levdex\"") || logs.contains("levdex"),
        "{logs}"
    );
    for forbidden in [
        "tok-levdex",
        "wrong-token-xyz",
        "authorization",
        "Bearer",
        "secret=qq",
    ] {
        assert!(!logs.contains(forbidden), "log leaked {forbidden}: {logs}");
    }
}
