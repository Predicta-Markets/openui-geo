//! Datasets whose file is an `s3://` object: `POST /v1/query` reads a server-made local copy.
//! The database and S3 are this run's (PostGIS, rustfs).
mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{FileStore, Kind, NewDataset, S3FileStore, Source};
use geo_server::app::Router;
use serde_json::{Value, json};

fn testdata(name: &str) -> PathBuf {
    std::fs::canonicalize(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../testdata")
            .join(name),
    )
    .unwrap()
}

fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

struct Env {
    db: TestDb,
    cache: tempfile::TempDir,
    store: Arc<S3FileStore>,
    bucket: String,
    tag: String,
}

impl Env {
    async fn new() -> Self {
        let db = TestDb::new().await;
        let cache = tempfile::tempdir().unwrap();
        let config = config_with(&[]);
        let store = Arc::new(s3_store(&config));
        let bucket = config.managed_storage().unwrap().bucket;
        Self {
            db,
            cache,
            store,
            bucket,
            tag: unique(),
        }
    }

    /// A router with the cache in this test's folder and the given settings on top.
    fn app(&self, extra: &[(&str, &str)]) -> Router {
        let derived = std::env::temp_dir().join(format!("geo-derived-{}", unique()));
        let mut pairs = vec![
            ("GEO_QUERY_CACHE_DIR", self.cache.path().to_str().unwrap()),
            ("GEO_QUERY_DERIVED_DIR", derived.to_str().unwrap()),
        ];
        pairs.extend_from_slice(extra);
        router_with_pool(
            config_with(&pairs),
            self.db.pool.clone(),
            self.store.clone(),
        )
    }

    /// Stores `file` under `key` and returns its `s3://` location.
    async fn put(&self, key: &str, file: &Path) -> String {
        self.store
            .put(&format!("testdata/query-cache-{}/{key}", self.tag), file)
            .await
            .unwrap()
    }

    async fn register(&self, owner: &str, location: &str) -> String {
        let id = format!("ds_qc_{}_{}", self.tag, unique());
        geo_registry::insert(
            &self.db.pool,
            &NewDataset {
                id: id.clone(),
                kind: Kind::Table,
                source: Source::Duckdb,
                name: id.clone(),
                location: location.into(),
                tiles_path: None,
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
            },
        )
        .await
        .unwrap();
        id
    }

    fn copies(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.cache.path())
            .map(|d| {
                d.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

fn query(token: &str, sql: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/query")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"sql": sql, "format": "json"}).to_string(),
        ))
        .unwrap()
}

async fn count(app: &Router, token: &str, id: &str) -> (StatusCode, Value) {
    let (res, body) = send(
        app,
        query(token, &format!("SELECT count(*) AS n FROM {id}")),
    )
    .await;
    (res.status(), json(&body))
}

#[tokio::test]
async fn a_table_at_an_s3_location_is_queried_through_a_local_copy() {
    let e = Env::new().await;
    let app = e.app(&[]);
    let location = e
        .put(
            "wards.geoparquet",
            &testdata("nairobi_wards_sample.geoparquet"),
        )
        .await;
    let id = e.register("levdex", &location).await;

    let (status, body) = count(&app, "tok-levdex", &id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["rows"][0]["n"], 12);
    let copies = e.copies();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(copies[0].starts_with(&format!("{id}-")), "{copies:?}");

    // A second query uses the copy: the object can go and the answer stays.
    e.store.remove_location(&location).await.unwrap();
    let (status, body) = count(&app, "tok-levdex", &id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["rows"][0]["n"], 12);
    e.db.drop_db().await;
}

#[tokio::test]
async fn another_hosts_dataset_is_refused_before_anything_is_copied() {
    let e = Env::new().await;
    let app = e.app(&[]);
    let location = e
        .put(
            "wards.geoparquet",
            &testdata("nairobi_wards_sample.geoparquet"),
        )
        .await;
    let id = e.register("levdex", &location).await;

    let (status, body) = count(&app, "tok-other", &id).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(e.copies().is_empty(), "{:?}", e.copies());
    let _ = e.store.remove_location(&location).await;
    e.db.drop_db().await;
}

#[tokio::test]
async fn a_file_over_the_limit_is_refused_and_leaves_no_copy() {
    let e = Env::new().await;
    let app = e.app(&[("GEO_QUERY_CACHE_MAX_FILE_BYTES", "1000")]);
    let location = e
        .put(
            "wards.geoparquet",
            &testdata("nairobi_wards_sample.geoparquet"),
        )
        .await;
    let id = e.register("levdex", &location).await;

    let (status, body) = count(&app, "tok-levdex", &id).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "dataset_unsupported_location");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("larger than"), "{message}");
    assert!(!message.contains("s3://"), "{message}");
    assert!(e.copies().is_empty(), "{:?}", e.copies());
    let _ = e.store.remove_location(&location).await;
    e.db.drop_db().await;
}

#[tokio::test]
async fn a_missing_object_is_a_clear_refusal() {
    let e = Env::new().await;
    let app = e.app(&[]);
    let id = e
        .register(
            "levdex",
            &format!("s3://{}/testdata/no-such-{}.parquet", e.bucket, e.tag),
        )
        .await;

    let (status, body) = count(&app, "tok-levdex", &id).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("its file is missing"), "{message}");
    assert!(e.copies().is_empty());
    e.db.drop_db().await;
}

#[tokio::test]
async fn a_file_replaced_at_the_same_location_is_read_again_after_the_ttl() {
    let e = Env::new().await;
    let long = e.app(&[("GEO_QUERY_CACHE_TTL_SECS", "3600")]);
    let short = e.app(&[("GEO_QUERY_CACHE_TTL_SECS", "1")]);
    let first = e
        .put(
            "data.geoparquet",
            &testdata("nairobi_wards_sample.geoparquet"),
        )
        .await;
    let id = e.register("levdex", &first).await;
    let (_, body) = count(&long, "tok-levdex", &id).await;
    assert_eq!(body["rows"][0]["n"], 12, "{body}");

    // The host replaces the file at the same URL.
    let again = e
        .put("data.geoparquet", &testdata("stages_sample.geoparquet"))
        .await;
    assert_eq!(again, first);
    let (_, body) = count(&long, "tok-levdex", &id).await;
    assert_eq!(body["rows"][0]["n"], 12, "the copy is still fresh: {body}");
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let (_, body) = count(&short, "tok-levdex", &id).await;
    assert_eq!(body["rows"][0]["n"], 500, "the file is read again: {body}");
    let _ = e.store.remove_location(&first).await;
    e.db.drop_db().await;
}

#[tokio::test]
async fn a_deleted_dataset_can_no_longer_be_queried_and_its_copy_is_swept() {
    let e = Env::new().await;
    let app = e.app(&[("GEO_QUERY_CACHE_TTL_SECS", "1")]);
    let location = e
        .put(
            "wards.geoparquet",
            &testdata("nairobi_wards_sample.geoparquet"),
        )
        .await;
    let id = e.register("levdex", &location).await;
    let (status, body) = count(&app, "tok-levdex", &id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(e.copies().len(), 1);

    let (res, _) = send(
        &app,
        Request::builder()
            .method("DELETE")
            .uri(format!("/v1/datasets/{id}"))
            .header("authorization", "Bearer tok-levdex")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (status, body) = count(&app, "tok-levdex", &id).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    // The next copy made by any query sweeps what has outlived the TTL.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let other = e
        .put(
            "other.geoparquet",
            &testdata("nairobi_wards_sample.geoparquet"),
        )
        .await;
    let other_id = e.register("levdex", &other).await;
    let (status, body) = count(&app, "tok-levdex", &other_id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let copies = e.copies();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(copies[0].starts_with(&format!("{other_id}-")), "{copies:?}");
    let _ = e.store.remove_location(&location).await;
    let _ = e.store.remove_location(&other).await;
    e.db.drop_db().await;
}
