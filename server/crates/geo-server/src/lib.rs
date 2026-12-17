pub mod app;
pub mod auth;
pub mod cli;
pub mod config;
pub mod datasets;
pub mod db;
pub mod error;
pub mod expiry;
pub mod ingest;
pub mod jobs;
pub mod openapi;
pub mod raster;
pub mod telemetry;

use std::sync::Arc;

use app::{AppState, build_router};
use config::Config;

/// Connect, bind and serve until SIGTERM or ctrl-c.
pub async fn serve(config: Config) -> Result<(), String> {
    let pool = db::connect(&config.database_url)
        .await
        .map_err(|e| format!("cannot connect to the database: {e}"))?;
    let bind = config.bind;
    let interval = config.expiry_interval_secs;
    let store: Arc<dyn geo_registry::FileStore> = match config.s3.bucket.as_deref() {
        Some(bucket) => Arc::new(geo_registry::S3FileStore::new(
            bucket,
            config.s3.endpoint_url.as_deref(),
            config.s3.region.as_deref().unwrap_or("us-east-1"),
            config.s3.access_key_id.as_deref().unwrap_or_default(),
            config.s3.secret_access_key.as_deref().unwrap_or_default(),
        )),
        None => Arc::new(geo_registry::LoggingFileStore),
    };
    // Jobs run in this process, so any job still `running` was lost with the last one.
    match geo_registry::jobs::fail_interrupted(&pool).await {
        Ok(0) => {}
        Ok(n) => tracing::warn!(count = n, "failed jobs interrupted by a restart"),
        Err(e) => return Err(format!("cannot clear interrupted jobs: {e}")),
    }
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let expiry = (interval > 0).then(|| {
        expiry::spawn(
            pool.clone(),
            store.clone(),
            std::time::Duration::from_secs(interval),
            stopped,
        )
    });
    let app = build_router(AppState {
        config: Arc::new(config),
        pool,
        store,
    });
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| format!("cannot bind {bind}: {e}"))?;
    tracing::info!(%bind, "geo-server listening");
    let served = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| format!("server error: {e}"));
    let _ = stop.send(true);
    if let Some(handle) = expiry {
        let _ = handle.await;
    }
    served
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("shutting down");
}
