#![allow(dead_code)]
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, Response};
use geo_server::app::{AppState, Router, build_router};
use geo_server::config::Config;
use http_body_util::BodyExt;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

pub fn config_with(extra: &[(&str, &str)]) -> Config {
    let db = std::env::var("GEO_DATABASE_URL").expect("GEO_DATABASE_URL is set");
    let mut pairs: Vec<(String, String)> = vec![
        ("GEO_SERVER_BIND".into(), "127.0.0.1:0".into()),
        (
            "GEO_SERVER_TOKEN".into(),
            "levdex=tok-levdex,other=tok-other".into(),
        ),
        ("GEO_DATABASE_URL".into(), db),
    ];
    for (k, v) in extra {
        pairs.retain(|(pk, _)| pk != k);
        pairs.push((k.to_string(), v.to_string()));
    }
    Config::from_lookup(|k| pairs.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.clone())).unwrap()
}

pub fn router_with(config: Config) -> Router {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(std::time::Duration::from_secs(2))
        .connect_lazy(&config.database_url)
        .unwrap();
    build_router(AppState {
        config: Arc::new(config),
        pool,
    })
}

pub fn router() -> Router {
    router_with(config_with(&[]))
}

pub async fn send(app: &Router, req: Request<Body>) -> (Response<Body>, Vec<u8>) {
    let res = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes().to_vec();
    (Response::from_parts(parts, Body::empty()), bytes)
}

pub fn get(path: &str) -> Request<Body> {
    Request::builder().uri(path).body(Body::empty()).unwrap()
}

pub fn get_with_token(path: &str, token: &str) -> Request<Body> {
    Request::builder()
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

pub fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).unwrap()
}

pub fn assert_error_shape(bytes: &[u8], code: &str) {
    let v = json(bytes);
    assert_eq!(v["error"]["code"], code, "{v}");
    assert!(v["error"]["message"].is_string());
    assert!(v["error"].get("detail").is_some());
}
