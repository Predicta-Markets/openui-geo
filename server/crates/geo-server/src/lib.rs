pub mod access;
pub mod app;
pub mod auth;
pub mod backfill;
pub mod boundaries;
pub mod cli;
pub mod config;
pub mod crosswalks;
pub mod datasets;
pub mod db;
pub mod error;
pub mod expiry;
pub mod geographies;
pub mod geomatch_source;
pub mod ingest;
pub mod jobs;
pub mod llm;
pub mod mcp;
pub mod openapi;
pub mod postgis_sources;
pub mod projection_source;
pub mod projections;
pub mod query;
pub mod query_cache;
pub mod raster;
pub mod ratelimit;
pub mod reaggregate;
pub mod sign;
pub mod telemetry;
pub mod tiles;

use std::sync::Arc;

use app::{AppState, build_router};
use config::Config;

/// Connect, bind and serve until SIGTERM or ctrl-c.
pub async fn serve(config: Config) -> Result<(), String> {
    let Some(dir) = config.duckdb_extension_dir.as_deref() else {
        return Err(
            "spatial extension not found in GEO_DUCKDB_EXTENSION_DIR (unset); see .arya/Dockerfile"
                .into(),
        );
    };
    geo_query::duck::check_extension(std::path::Path::new(dir))?;
    // h3 is soft: the server starts without it, and only HexLayer's h3_* queries fail.
    if !geo_query::duck::h3_available(std::path::Path::new(dir)) {
        tracing::warn!(
            "DuckDB h3 extension not loaded from GEO_DUCKDB_EXTENSION_DIR; HexLayer aggregation will fail (install it there as server/Dockerfile does)"
        );
    }
    // Unscoped connections are open to every token host, so warn when there is more than one host.
    if config.tokens.len() > 1 {
        for (name, _) in config
            .pg_connections
            .iter()
            .filter(|(_, c)| c.hosts.is_none())
        {
            tracing::warn!(
                connection = %name,
                "GEO_PG_CONNECTIONS connection has no hosts list, so every host can register datasets on it; set hosts to limit it"
            );
        }
    }
    let pool = db::connect(&config.database_url)
        .await
        .map_err(|e| format!("cannot connect to the database: {e}"))?;
    let bind = config.bind;
    let interval = config.expiry_interval_secs;
    let store: Arc<dyn geo_registry::FileStore> = match config.managed_storage() {
        Some(settings) => {
            Arc::new(geo_registry::S3FileStore::new(settings).map_err(|e| e.to_string())?)
        }
        None => Arc::new(geo_registry::LoggingFileStore),
    };
    // Jobs run in this process, so any job still `running` was lost with the last one.
    match geo_registry::jobs::fail_interrupted(&pool).await {
        Ok(0) => {}
        Ok(n) => tracing::warn!(count = n, "failed jobs interrupted by a restart"),
        Err(e) => return Err(format!("cannot clear interrupted jobs: {e}")),
    }
    // A crash during an earlier registration can leave scratch tables; drop the stale ones first.
    match geo_registry::boundary_ingest::sweep_scratch(&pool).await {
        Ok(dropped) if !dropped.is_empty() => {
            tracing::info!(
                count = dropped.len(),
                "dropped stale boundary scratch tables"
            );
        }
        Ok(_) => {}
        Err(e) => tracing::warn!(error = %e, "could not sweep boundary scratch tables"),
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
    let projections = Arc::new(
        projection_source::HttpSource::new(config.allow_private_sources.clone())
            .map_err(|e| format!("cannot start the HTTP client: {e}"))?,
    );
    let pg = postgis_sources::pools(&config)?;
    let app = build_router(AppState {
        config: Arc::new(config),
        pool,
        pg,
        store,
        projections,
        tiles: Default::default(),
        limits: Default::default(),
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
