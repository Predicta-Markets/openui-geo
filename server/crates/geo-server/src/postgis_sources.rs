//! Live PostGIS sources (OUG-23): a table or a tile function on a server-configured connection,
//! registered as a dataset. A request names a connection; it never carries a URL. Every catalog
//! query here is a string literal with bound parameters (architecture rule C): request identifiers
//! are checked, never formatted into SQL.

use std::collections::HashMap;
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

use crate::config::Config;

/// One lazily connected pool per configured connection. Pools connect on first use, so a
/// connection that is down at startup does not stop the server.
pub fn pools(config: &Config) -> Result<HashMap<String, PgPool>, String> {
    config
        .pg_connections
        .iter()
        .map(|(name, c)| {
            let pool = PgPoolOptions::new()
                .max_connections(4)
                .acquire_timeout(Duration::from_secs(5))
                .connect_lazy(&c.url)
                .map_err(|_| {
                    format!("GEO_PG_CONNECTIONS: connection {name:?} is not a valid PostgreSQL URL")
                })?;
            Ok((name.clone(), pool))
        })
        .collect()
}
