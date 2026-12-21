//! Live PostGIS sources (OUG-23): a table or a tile function on a server-configured connection,
//! registered as a dataset. A request names a connection; it never carries a URL. Every catalog
//! query here is a string literal with bound parameters (architecture rule C): request identifiers
//! are checked, never formatted into SQL.

use std::collections::HashMap;
use std::time::Duration;

use geo_registry::{Dataset, Kind, LiveSource, NewDataset, Source};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

use crate::access::internal;
use crate::app::AppState;
use crate::config::Config;
use crate::error::ApiError;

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

/// A JSON body of `POST /v1/datasets` that carries `source`. Only `postgis` exists yet; uploads
/// (multipart) and register-by-URL (JSON without `source`) are dispatched in `datasets::create`.
#[derive(Debug, Deserialize)]
#[serde(tag = "source", rename_all = "lowercase")]
pub enum RegisterBody {
    Postgis(PostgisBody),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostgisBody {
    /// A connection name from `GEO_PG_CONNECTIONS`.
    pub connection: String,
    /// `schema.table`. Exactly one of `table` and `function`.
    pub table: Option<String>,
    /// `schema.function`, with the tile signature `(z integer, x integer, y integer, query json)`
    /// returning bytea.
    pub function: Option<String>,
    pub name: Option<String>,
    /// Seconds a tile may be cached. Unset uses the connection default.
    pub max_age: Option<u32>,
}

/// The signature a tile function must have. The catalog check in `function_dataset` compares the
/// argument OIDs (int4, int4, int4, json) and the bytea return type.
const TILE_SIGNATURE: &str = "z integer, x integer, y integer, query json";

fn valid_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && s.len() <= 63
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `schema.name` with plain identifiers, outside the system schemas.
fn split_object(raw: &str) -> Result<(String, String), ApiError> {
    let bad = || {
        ApiError::bad_request(
            "table and function must be schema.name with letters, digits and _, for example public.wards.",
        )
    };
    let (schema, name) = raw.split_once('.').ok_or_else(bad)?;
    if !valid_ident(schema) || !valid_ident(name) {
        return Err(bad());
    }
    let lower = schema.to_ascii_lowercase();
    if lower.starts_with("pg_") || lower == "information_schema" {
        return Err(ApiError::bad_request(
            "System schemas cannot be registered.",
        ));
    }
    Ok((schema.to_string(), name.to_string()))
}

fn db_error(e: sqlx::Error) -> ApiError {
    tracing::error!(error = %e, "live source catalog query failed");
    ApiError::unavailable()
}

/// The pool for `name`, if `host` may use that connection. An unknown name and a name whose `hosts`
/// list leaves `host` out get the same refusal, so a host cannot learn which connections exist. Runs
/// before any use of the pool: a refused request never reaches the connection's role.
fn connection_for<'a>(state: &'a AppState, host: &str, name: &str) -> Result<&'a PgPool, ApiError> {
    let allowed = match state.config.pg_connections.get(name) {
        None => false,
        Some(c) => match &c.hosts {
            None => true,
            Some(hosts) => hosts.contains(host),
        },
    };
    match state.pg.get(name) {
        Some(pool) if allowed => Ok(pool),
        _ => Err(ApiError::bad_request(format!(
            "Connection {name:?} is not configured on this server."
        ))),
    }
}

/// Register a live PostGIS source for `host`. Checks run before anything is recorded: the
/// connection's scope and role, then the table or the function.
pub async fn register(state: &AppState, host: &str, body: Value) -> Result<Dataset, ApiError> {
    let RegisterBody::Postgis(b) = serde_json::from_value(body).map_err(|e| {
        ApiError::bad_request(format!(
            "Body must be {{\"source\": \"postgis\", \"connection\": \"<name>\", \"table\" or \"function\"}}: {e}"
        ))
    })?;
    let pool = connection_for(state, host, &b.connection)?;
    if b.max_age.is_some_and(|m| !(1..=86_400).contains(&m)) {
        return Err(ApiError::bad_request(
            "max_age must be between 1 and 86400 seconds.",
        ));
    }
    let new = match (&b.table, &b.function) {
        (Some(table), None) => {
            check_role(pool).await?;
            table_dataset(pool, host, &b, table).await?
        }
        (None, Some(function)) => {
            check_role(pool).await?;
            function_dataset(pool, host, &b, function).await?
        }
        _ => {
            return Err(ApiError::bad_request(
                "Send exactly one of table or function.",
            ));
        }
    };
    let live = LiveSource {
        connection: b.connection.clone(),
        max_age: b.max_age.map(|m| m as i32),
    };
    geo_registry::insert_live(&state.pool, &new, &live)
        .await
        .map_err(internal)
}

/// The connection's role must be a plain login role: no superuser, no BYPASSRLS, no server-file or
/// program rights, and no installed extension that reaches another database. The check runs at
/// registration; a later change to the role is an operator action (see Follow-ups).
async fn check_role(pool: &PgPool) -> Result<(), ApiError> {
    let (superuser, bypass_rls, server_files, side_channel): (bool, bool, bool, bool) =
        sqlx::query_as::<_, (bool, bool, bool, bool)>(
            "SELECT r.rolsuper, r.rolbypassrls, \
               EXISTS (SELECT 1 FROM pg_roles g \
                       WHERE g.rolname IN ('pg_write_server_files', 'pg_read_server_files', 'pg_execute_server_program') \
                         AND pg_has_role(current_user, g.oid, 'MEMBER')) AS server_files, \
               EXISTS (SELECT 1 FROM pg_extension WHERE extname IN ('dblink', 'postgres_fdw')) AS side_channel \
             FROM pg_roles r WHERE r.rolname = current_user",
        )
        .fetch_one(pool)
        .await
        .map_err(db_error)?;
    if superuser {
        return Err(ApiError::bad_request(
            "The connection's role is a superuser. Configure a read-only login role for it.",
        ));
    }
    if bypass_rls {
        return Err(ApiError::bad_request(
            "The connection's role bypasses row-level security. Use a role without BYPASSRLS.",
        ));
    }
    if server_files {
        return Err(ApiError::bad_request(
            "The connection's role can read or write server files or run programs. Use a role without those memberships.",
        ));
    }
    if side_channel {
        return Err(ApiError::bad_request(
            "dblink or postgres_fdw is installed in this database, so queries could reach other databases. Remove the extension or use another database.",
        ));
    }
    Ok(())
}

async fn table_dataset(
    pool: &PgPool,
    host: &str,
    b: &PostgisBody,
    raw: &str,
) -> Result<NewDataset, ApiError> {
    let (schema, table) = split_object(raw)?;
    // Estimates only: reltuples, geometry_columns and pg_stats. Never count(*) on a live table.
    let (reltuples, writable): (f64, bool) = sqlx::query_as::<_, (f64, bool)>(
        "SELECT c.reltuples::float8, \
           has_table_privilege(current_user, c.oid, 'INSERT') \
           OR has_table_privilege(current_user, c.oid, 'UPDATE') \
           OR has_table_privilege(current_user, c.oid, 'DELETE') \
           OR has_table_privilege(current_user, c.oid, 'TRUNCATE') \
         FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind IN ('r', 'p', 'v', 'm')",
    )
    .bind(&schema)
    .bind(&table)
    .fetch_optional(pool)
    .await
    .map_err(db_error)?
    .ok_or_else(|| {
        ApiError::bad_request(format!(
            "No table {schema}.{table} is visible to the connection's role."
        ))
    })?;
    if writable {
        return Err(ApiError::bad_request(
            "The connection's role can write to this table. Use a role with SELECT only.",
        ));
    }
    let (geom, srid): (String, i32) = sqlx::query_as::<_, (String, i32)>(
        "SELECT f_geometry_column::text, srid FROM geometry_columns \
         WHERE f_table_schema = $1 AND f_table_name = $2 \
         ORDER BY (f_geometry_column = 'geom') DESC, f_geometry_column LIMIT 1",
    )
    .bind(&schema)
    .bind(&table)
    .fetch_optional(pool)
    .await
    .map_err(db_error)?
    .ok_or_else(|| {
        ApiError::bad_request(format!(
            "{schema}.{table} has no geometry column registered in geometry_columns."
        ))
    })?;
    let columns: Vec<(String, String)> = sqlx::query_as::<_, (String, String)>(
        "SELECT a.attname::text, ty.typname::text \
         FROM pg_attribute a \
         JOIN pg_class c ON c.oid = a.attrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         JOIN pg_type ty ON ty.oid = a.atttypid \
         WHERE n.nspname = $1 AND c.relname = $2 AND a.attnum > 0 AND NOT a.attisdropped \
         ORDER BY a.attnum",
    )
    .bind(&schema)
    .bind(&table)
    .fetch_all(pool)
    .await
    .map_err(db_error)?;
    let (x0, y0, x1, y1): (Option<f64>, Option<f64>, Option<f64>, Option<f64>) =
        sqlx::query_as::<_, (Option<f64>, Option<f64>, Option<f64>, Option<f64>)>(
            "SELECT ST_XMin(g), ST_YMin(g), ST_XMax(g), ST_YMax(g) FROM ( \
               SELECT ST_Transform(ST_SetSRID(ST_EstimatedExtent($1::text, $2::text, $3::text)::geometry, \
                      CASE WHEN $4 > 0 THEN $4 ELSE 4326 END), 4326) AS g) s",
        )
        .bind(&schema)
        .bind(&table)
        .bind(&geom)
        .bind(srid)
        .fetch_one(pool)
        .await
        .map_err(db_error)?;
    let stat_rows: Vec<(String, Option<f32>, Option<f32>)> =
        sqlx::query_as::<_, (String, Option<f32>, Option<f32>)>(
            "SELECT attname::text, null_frac, n_distinct FROM pg_stats \
             WHERE schemaname = $1 AND tablename = $2",
        )
        .bind(&schema)
        .bind(&table)
        .fetch_all(pool)
        .await
        .map_err(db_error)?;
    let stats_columns: serde_json::Map<String, Value> = stat_rows
        .into_iter()
        .map(|(name, null_frac, n_distinct)| {
            (
                name,
                json!({ "null_frac": null_frac, "n_distinct": n_distinct }),
            )
        })
        .collect();
    let extent = match (x0, y0, x1, y1) {
        (Some(a), Some(b), Some(c), Some(d)) => Some(vec![a, b, c, d]),
        _ => None,
    };
    let schema_columns: Vec<Value> = columns
        .iter()
        .map(|(n, ty)| json!({ "name": n, "type": ty }))
        .collect();
    Ok(NewDataset {
        id: new_id(),
        kind: Kind::Vector,
        source: Source::Postgis,
        name: b.name.clone().unwrap_or_else(|| table.clone()),
        location: format!("{schema}.{table}"),
        geometry_ref: Some(json!({ "column": geom })),
        crs_source: (srid > 0).then(|| format!("EPSG:{srid}")),
        schema: json!({ "columns": schema_columns }),
        provenance: json!({ "postgis_object": "table" }),
        owner_host: host.to_string(),
        expires_at: None,
        pinned: false,
        managed: false,
        // reltuples is -1 before the first ANALYZE: no estimate, so no count.
        row_count: (reltuples >= 0.0).then(|| reltuples.round() as i64),
        extent,
        stats: Some(json!({ "columns": stats_columns })),
        tiles_path: None,
    })
}

async fn function_dataset(
    pool: &PgPool,
    host: &str,
    b: &PostgisBody,
    raw: &str,
) -> Result<NewDataset, ApiError> {
    let (schema, name) = split_object(raw)?;
    // A function must match the tile signature exactly and be callable by the role. SECURITY
    // DEFINER runs as the owner, outside the connection role's limits, so it is refused below.
    let rows: Vec<(bool, bool)> = sqlx::query_as::<_, (bool, bool)>(
        "SELECT p.prosecdef, \
           p.pronargs = 4 AND p.proargtypes::text = '23 23 23 114' \
           AND p.prorettype = 'bytea'::regtype::oid AND NOT p.proretset AND p.prokind = 'f' \
           AND has_function_privilege(current_user, p.oid, 'EXECUTE') AS matches \
         FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace \
         WHERE n.nspname = $1 AND p.proname = $2",
    )
    .bind(&schema)
    .bind(&name)
    .fetch_all(pool)
    .await
    .map_err(db_error)?;
    let secdef = rows.iter().any(|(secdef, matches)| *matches && *secdef);
    let matched = rows.iter().any(|(_, matches)| *matches);
    if !matched {
        return Err(ApiError::bad_request(format!(
            "{schema}.{name} must be a function ({TILE_SIGNATURE}) returning bytea that the connection's role can execute."
        )));
    }
    if secdef {
        return Err(ApiError::bad_request(format!(
            "{schema}.{name} is SECURITY DEFINER, so it runs outside the connection's role. Make it SECURITY INVOKER."
        )));
    }
    Ok(NewDataset {
        id: new_id(),
        kind: Kind::Vector,
        source: Source::Postgis,
        name: b.name.clone().unwrap_or_else(|| name.clone()),
        location: format!("{schema}.{name}"),
        geometry_ref: None,
        crs_source: None,
        schema: json!({ "columns": [], "function": { "signature": TILE_SIGNATURE, "returns": "bytea" } }),
        provenance: json!({ "postgis_object": "function" }),
        owner_host: host.to_string(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: None,
        extent: None,
        stats: None,
        tiles_path: None,
    })
}

fn new_id() -> String {
    format!("ds_{}", uuid::Uuid::new_v4().simple())
}
