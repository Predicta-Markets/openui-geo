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
    // The S3 settings of this run (rustfs), so registration tests can store objects.
    for key in [
        "GEO_S3_ENDPOINT_URL",
        "GEO_S3_BUCKET",
        "GEO_S3_REGION",
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
    ] {
        if let Ok(v) = std::env::var(key) {
            pairs.push((key.into(), v));
        }
    }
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
        store: Arc::new(geo_registry::LoggingFileStore),
    })
}

/// A router over an existing pool, with a custom file store.
pub fn router_with_pool(
    config: Config,
    pool: sqlx::PgPool,
    store: Arc<dyn geo_registry::FileStore>,
) -> Router {
    build_router(AppState {
        config: Arc::new(config),
        pool,
        store,
    })
}

/// The S3 store of this run, as the server builds it from its config.
pub fn s3_store(config: &Config) -> geo_registry::S3FileStore {
    let s3 = &config.s3;
    geo_registry::S3FileStore::new(
        s3.bucket.as_deref().expect("GEO_S3_BUCKET is set"),
        s3.endpoint_url.as_deref(),
        s3.region.as_deref().unwrap_or("us-east-1"),
        s3.access_key_id.as_deref().unwrap_or_default(),
        s3.secret_access_key.as_deref().unwrap_or_default(),
    )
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

/// A throwaway migrated database; call `drop_db` at the end.
pub struct TestDb {
    pub pool: sqlx::PgPool,
    admin_url: String,
    name: String,
}

impl TestDb {
    pub async fn new() -> Self {
        use sqlx::Connection;
        let admin_url = std::env::var("GEO_DATABASE_URL").expect("GEO_DATABASE_URL is set");
        let name = format!("geo_srv_{}", uuid::Uuid::new_v4().simple());
        let mut admin = sqlx::PgConnection::connect(&admin_url).await.unwrap();
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&mut admin)
            .await
            .unwrap();
        let (base, _) = admin_url.rsplit_once('/').unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect(&format!("{base}/{name}"))
            .await
            .unwrap();
        geo_server::db::migrate(&pool).await.unwrap();
        Self {
            pool,
            admin_url,
            name,
        }
    }

    pub async fn drop_db(self) {
        use sqlx::Connection;
        self.pool.close().await;
        let mut admin = sqlx::PgConnection::connect(&self.admin_url).await.unwrap();
        sqlx::query(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .execute(&mut admin)
            .await
            .unwrap();
    }
}

pub fn request(method: &str, path: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}
