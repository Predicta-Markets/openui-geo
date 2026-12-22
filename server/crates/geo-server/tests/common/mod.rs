#![allow(dead_code)]
use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, Response};
use geo_server::app::{AppState, Router, build_router};
use geo_server::config::Config;
use geo_server::projection_source::ProjectionSource;
use http_body_util::BodyExt;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

/// Serves projection files from memory, keyed by URL. No test reaches the network.
#[derive(Default)]
pub struct FixtureSource {
    pub files: HashMap<String, Vec<u8>>,
}

#[async_trait::async_trait]
impl ProjectionSource for FixtureSource {
    async fn fetch(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
        let bytes = self
            .files
            .get(url)
            .ok_or_else(|| format!("no fixture for {url}"))?;
        if bytes.len() as u64 > max_bytes {
            return Err(format!("the file is larger than {max_bytes} bytes"));
        }
        Ok(bytes.clone())
    }
}

pub fn config_with(extra: &[(&str, &str)]) -> Config {
    let db = std::env::var("GEO_DATABASE_URL").expect("GEO_DATABASE_URL is set");
    let mut pairs: Vec<(String, String)> = vec![
        ("GEO_SERVER_BIND".into(), "127.0.0.1:0".into()),
        (
            "GEO_SERVER_TOKEN".into(),
            "levdex=tok-levdex,other=tok-other".into(),
        ),
        ("GEO_DATABASE_URL".into(), db),
        (
            "GEO_TILE_SIGNING_SECRET".into(),
            "test-signing-secret".into(),
        ),
        ("GEO_DUCKDB_EXTENSION_DIR".into(), extension_dir()),
        // Copies of `s3://` files go in one folder for the whole test run, not the working directory.
        (
            "GEO_QUERY_CACHE_DIR".into(),
            std::env::temp_dir()
                .join("geo-server-tests-query-cache")
                .to_string_lossy()
                .into_owned(),
        ),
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
        pg: geo_server::postgis_sources::pools(&config).unwrap(),
        config: Arc::new(config),
        pool,
        store: Arc::new(geo_registry::LoggingFileStore),
        projections: Arc::new(FixtureSource::default()),
        tiles: Default::default(),
        limits: Default::default(),
    })
}

/// A router over an existing pool, with a custom file store.
pub fn router_with_pool(
    config: Config,
    pool: sqlx::PgPool,
    store: Arc<dyn geo_registry::FileStore>,
) -> Router {
    router_with_sources(config, pool, store, Arc::new(FixtureSource::default()))
}

/// A router over an existing pool, with a custom file store and projection source.
pub fn router_with_sources(
    config: Config,
    pool: sqlx::PgPool,
    store: Arc<dyn geo_registry::FileStore>,
    projections: Arc<dyn ProjectionSource>,
) -> Router {
    build_router(AppState {
        pg: geo_server::postgis_sources::pools(&config).unwrap(),
        config: Arc::new(config),
        pool,
        store,
        projections,
        tiles: Default::default(),
        limits: Default::default(),
    })
}

/// The S3 store of this run, as the server builds it from its config.
pub fn s3_store(config: &Config) -> geo_registry::S3FileStore {
    let settings = config
        .managed_storage()
        .expect("GEO_S3_BUCKET and keys are set");
    geo_registry::S3FileStore::new(settings).expect("S3 client")
}

/// Create `bucket` on the run's S3 store if it does not exist yet. Operators create buckets;
/// `object_store` cannot, so tests use the AWS SDK for this one call.
pub async fn ensure_bucket(config: &Config, bucket: &str) {
    use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
    let s = config
        .managed_storage()
        .expect("GEO_S3_BUCKET and keys are set");
    let mut conf = aws_sdk_s3::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new(s.region.clone()))
        .credentials_provider(Credentials::new(
            &s.access_key_id,
            &s.secret_access_key,
            None,
            None,
            "geo-server-tests",
        ))
        .force_path_style(true);
    if let Some(url) = &s.endpoint_url {
        conf = conf.endpoint_url(url);
    }
    let client = aws_sdk_s3::Client::from_conf(conf.build());
    if client.head_bucket().bucket(bucket).send().await.is_ok() {
        return;
    }
    if let Err(e) = client.create_bucket().bucket(bucket).send().await {
        // Another test may have created it in the meantime.
        assert!(
            client.head_bucket().bucket(bucket).send().await.is_ok(),
            "create bucket {bucket} failed: {e}"
        );
    }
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
    /// The URL of this test's database, as the server would use it.
    pub url: String,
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
            url: format!("{base}/{name}"),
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

/// The DuckDB spatial extension directory: `GEO_DUCKDB_EXTENSION_DIR` when it exists (the image),
/// else the shared cache directory that the same Dockerfile step fills (runs on an older image).
pub fn extension_dir() -> String {
    match std::env::var("GEO_DUCKDB_EXTENSION_DIR") {
        Ok(v) if !v.is_empty() && std::path::Path::new(&v).is_dir() => v,
        _ => "/cache/duckdb-extensions".into(),
    }
}

/// Run one statement given as text. Parallel test databases can race on cluster-wide roles
/// (`tuple concurrently updated`), so the statement is retried, as migration `0004` does.
pub async fn exec(pool: &sqlx::PgPool, sql: &str) {
    let mut attempt = 0u64;
    loop {
        match sqlx::query(sql).execute(pool).await {
            Ok(_) => return,
            Err(e) => {
                let code = e
                    .as_database_error()
                    .and_then(|d| d.code().map(|c| c.to_string()));
                let racing = matches!(code.as_deref(), Some("XX000" | "42710" | "23505"));
                attempt += 1;
                if !racing || attempt >= 40 {
                    // The SQL is not printed: it can carry a password.
                    panic!("statement failed: {e}");
                }
                tokio::time::sleep(std::time::Duration::from_millis(50 * attempt)).await;
            }
        }
    }
}

/// A connection URL for `role` on the same database and server as `db_url`.
pub fn role_url(db_url: &str, role: &str, password: &str) -> String {
    let rest = db_url.split_once("://").expect("a postgres URL").1;
    let host = rest.rsplit_once('@').expect("credentials in the URL").1;
    format!("postgres://{role}:{password}@{host}")
}
