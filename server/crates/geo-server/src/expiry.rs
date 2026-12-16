//! Removes expired, unpinned datasets (metadata, and files for managed ones) on an interval.

use std::sync::Arc;
use std::time::Duration;

use geo_registry::FileStore;
use sqlx::PgPool;
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// One pass. Returns the IDs removed.
pub async fn run_once(pool: &PgPool, store: &dyn FileStore) -> Vec<String> {
    match geo_registry::purge_expired(pool, store).await {
        Ok(ids) => {
            if !ids.is_empty() {
                tracing::info!(count = ids.len(), "removed expired datasets");
            }
            ids
        }
        Err(e) => {
            tracing::warn!(error = %e, "expiry run failed");
            Vec::new()
        }
    }
}

/// Run `run_once` every `interval` until `shutdown` turns true.
pub fn spawn(
    pool: PgPool,
    store: Arc<dyn FileStore>,
    interval: Duration,
    mut shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(interval);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = tick.tick() => { run_once(&pool, store.as_ref()).await; }
                _ = shutdown.changed() => break,
            }
        }
    })
}
