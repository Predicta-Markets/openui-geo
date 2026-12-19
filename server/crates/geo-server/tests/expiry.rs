mod common;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use geo_registry::{Dataset, FileStore, Kind, NewDataset, Source};
use geo_server::expiry;
use serde_json::json;

struct Recording(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl FileStore for Recording {
    async fn remove(&self, d: &Dataset) -> Result<(), String> {
        self.0.lock().unwrap().push(d.id.clone());
        Ok(())
    }
}

fn new(id: &str, expires: Option<&str>, pinned: bool, managed: bool) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind: Kind::Table,
        source: Source::Duckdb,
        name: id.into(),
        location: format!("s3://openui-geo/{id}"),
        tiles_path: None,
        geometry_ref: None,
        crs_source: None,
        schema: json!({"columns": []}),
        provenance: json!({}),
        owner_host: "levdex".into(),
        expires_at: expires.map(String::from),
        pinned,
        managed,
        row_count: None,
        extent: None,
        stats: None,
    }
}

#[tokio::test]
async fn run_once_removes_expired_unpinned_and_calls_store_for_managed_only() {
    let db = TestDb::new().await;
    let past = Some("2020-01-01T00:00:00Z");
    let future = Some("2999-01-01T00:00:00Z");
    for d in [
        new("ds_old_managed", past, false, true),
        new("ds_old_url", past, false, false),
        new("ds_old_pinned", past, true, true),
        new("ds_later", future, false, true),
    ] {
        geo_registry::insert(&db.pool, &d).await.unwrap();
    }
    let store = Recording(Mutex::new(vec![]));
    let removed = expiry::run_once(&db.pool, &store).await;
    assert_eq!(removed, ["ds_old_managed", "ds_old_url"]);
    assert_eq!(*store.0.lock().unwrap(), ["ds_old_managed"]);
    let mut left: Vec<_> = geo_registry::list(&db.pool, "levdex", None, None)
        .await
        .unwrap()
        .into_iter()
        .map(|d| d.id)
        .collect();
    left.sort();
    assert_eq!(left, ["ds_later", "ds_old_pinned"]);
    db.drop_db().await;
}

#[tokio::test]
async fn spawned_job_runs_and_stops_on_shutdown() {
    let db = TestDb::new().await;
    geo_registry::insert(
        &db.pool,
        &new("ds_gone", Some("2020-01-01T00:00:00Z"), false, false),
    )
    .await
    .unwrap();
    let store = Arc::new(Recording(Mutex::new(vec![])));
    let (stop, rx) = tokio::sync::watch::channel(false);
    let handle = expiry::spawn(db.pool.clone(), store, Duration::from_millis(50), rx);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        geo_registry::get(&db.pool, "ds_gone")
            .await
            .unwrap()
            .is_none()
    );
    stop.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("job stops")
        .unwrap();
    db.drop_db().await;
}
