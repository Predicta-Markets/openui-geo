//! PostGIS execution: a READ ONLY transaction under the `geo_query_ro` role with a statement timeout.
//!
//! Dataset IDs are rewritten to quoted `geo_data.<table>` names taken from the registry, never from the request.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use duckdb::arrow::array::{
    ArrayRef, BinaryArray, BooleanArray, Float32Array, Float64Array, Int16Array, Int32Array,
    Int64Array, RecordBatch, StringArray,
};
use duckdb::arrow::datatypes::{DataType, Field, Schema};
use sqlx::{Column, Executor, PgPool, Row, TypeInfo};

use crate::arrow::with_geoarrow;
use crate::duck::Output;
use crate::error::QueryError;
use crate::estimate;
use crate::guard::Validated;

pub const SCHEMA: &str = "geo_data";

/// Which role a PostGIS transaction runs as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Legacy `geo_data` datasets on the app's pool: `SET LOCAL ROLE geo_query_ro` (migration 0004).
    GeoQueryRo,
    /// A live source (OUG-23): the connection's own login role is the read-only role, so no
    /// `SET ROLE` runs. Its privileges are checked at registration.
    Login,
}

/// Parse a live source's `location`, written by registration as `schema.table` (OUG-23). The
/// identifiers were checked then; they are checked again here before they are quoted.
pub fn parse_table(location: &str) -> Result<(String, String), QueryError> {
    let ok = |s: &str| {
        let mut c = s.chars();
        matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
            && s.len() <= 63
            && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    };
    let bad = || {
        QueryError::DatasetUnsupportedLocation(format!(
            "A PostGIS location must look like schema.table, got {location:?}."
        ))
    };
    let (s, t) = location.split_once('.').ok_or_else(bad)?;
    let lower = s.to_ascii_lowercase();
    if !ok(s) || !ok(t) || lower.starts_with("pg_") || lower == "information_schema" {
        return Err(bad());
    }
    Ok((s.to_string(), t.to_string()))
}

/// Parse a registry `location` of a postgis dataset: `geo_data.<table>`.
pub fn parse_location(location: &str) -> Result<(String, String), QueryError> {
    let ok = |s: &str| {
        !s.is_empty()
            && s.len() <= 63
            && !s.as_bytes()[0].is_ascii_digit()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    match location.split_once('.') {
        Some((s, t)) if s == SCHEMA && ok(s) && ok(t) => Ok((s.to_string(), t.to_string())),
        _ => Err(QueryError::DatasetUnsupportedLocation(format!(
            "A postgis dataset location must look like {SCHEMA}.<table>, got {location:?}."
        ))),
    }
}

fn engine(e: impl std::fmt::Display) -> QueryError {
    QueryError::Engine(e.to_string())
}

fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn map_err(e: sqlx::Error, timeout_ms: u64) -> QueryError {
    if let sqlx::Error::Database(d) = &e {
        match d.code().as_deref() {
            Some("57014") => return QueryError::Timeout(timeout_ms),
            Some("42501") => return QueryError::rejected("Permission denied for this query."),
            Some("25006") => return QueryError::rejected("Only read-only queries are allowed."),
            _ => {}
        }
        return QueryError::Engine(d.message().to_string());
    }
    engine(e)
}

async fn begin<'a>(
    pool: &'a PgPool,
    timeout_ms: u64,
    role: Role,
) -> Result<sqlx::Transaction<'a, sqlx::Postgres>, QueryError> {
    let mut tx = pool.begin().await.map_err(|e| map_err(e, timeout_ms))?;
    let mut stmts = vec!["SET TRANSACTION READ ONLY".to_string()];
    if role == Role::GeoQueryRo {
        stmts.push("SET LOCAL ROLE geo_query_ro".to_string());
    }
    stmts.push(format!("SET LOCAL statement_timeout = {timeout_ms}"));
    for sql in stmts {
        sqlx::query(&sql)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_err(e, timeout_ms))?;
    }
    Ok(tx)
}

/// Run a validated query. `mapping` maps each dataset ID to `[schema, table]`.
/// `max_estimated_rows` is the cost guard's limit on the planner's row estimate.
pub async fn run(
    pool: &PgPool,
    timeout_ms: u64,
    max_rows: u32,
    max_estimated_rows: u64,
    mut validated: Validated,
    mapping: &HashMap<String, (String, String)>,
    role: Role,
) -> Result<Output, QueryError> {
    let map: HashMap<String, Vec<String>> = mapping
        .iter()
        .map(|(k, (s, t))| (k.clone(), vec![s.clone(), t.clone()]))
        .collect();
    validated.rewrite_tables(&map);
    let sql = validated.sql();
    let work = run_sql(pool, timeout_ms, max_rows, max_estimated_rows, sql, role);
    match tokio::time::timeout(Duration::from_millis(timeout_ms + 1000), work).await {
        Ok(r) => r,
        Err(_) => Err(QueryError::Timeout(timeout_ms)),
    }
}

/// The planner's largest row estimate. `EXPLAIN` without `ANALYZE` only plans, so nothing runs.
async fn estimate_rows(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    timeout_ms: u64,
    sql: &str,
) -> Result<Option<u64>, QueryError> {
    let plan: serde_json::Value = sqlx::query_scalar(&format!("EXPLAIN (FORMAT JSON) {sql}"))
        .fetch_one(&mut **tx)
        .await
        .map_err(|e| map_err(e, timeout_ms))?;
    Ok(estimate::largest(&plan, "Plan Rows"))
}

async fn run_sql(
    pool: &PgPool,
    timeout_ms: u64,
    max_rows: u32,
    max_estimated_rows: u64,
    sql: String,
    role: Role,
) -> Result<Output, QueryError> {
    let mut tx = begin(pool, timeout_ms, role).await?;
    let desc = (&mut *tx)
        .describe(&sql)
        .await
        .map_err(|e| map_err(e, timeout_ms))?;
    estimate::check(
        estimate_rows(&mut tx, timeout_ms, &sql).await?,
        max_estimated_rows,
    )?;
    let mut select = Vec::new();
    let mut geometry = Vec::new();
    let mut kinds = Vec::new();
    for c in desc.columns() {
        let n = c.name();
        let ty = c.type_info().name().to_ascii_lowercase();
        let q = ident(n);
        let (expr, kind) = match ty.as_str() {
            "geometry" | "geography" => {
                geometry.push(n.to_string());
                (format!("ST_AsBinary({q}) AS {q}"), 'b')
            }
            "bool" => (q.clone(), 'o'),
            "int2" => (q.clone(), 's'),
            "int4" => (q.clone(), 'i'),
            "int8" => (q.clone(), 'l'),
            "float4" => (q.clone(), 'f'),
            "float8" => (q.clone(), 'd'),
            "numeric" => (format!("{q}::float8 AS {q}"), 'd'),
            "bytea" => (q.clone(), 'b'),
            "text" | "varchar" | "bpchar" | "name" => (q.clone(), 't'),
            _ => (format!("{q}::text AS {q}"), 't'),
        };
        select.push(expr);
        kinds.push((n.to_string(), kind));
    }
    let wrapped = format!(
        "SELECT {} FROM ({sql}) AS q LIMIT {}",
        select.join(", "),
        max_rows as u64 + 1
    );
    let rows = sqlx::query(&wrapped)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| map_err(e, timeout_ms))?;
    let _ = tx.rollback().await;
    let overflow = rows.len() > max_rows as usize;
    let rows = &rows[..rows.len().min(max_rows as usize)];

    let mut fields = Vec::new();
    let mut arrays: Vec<ArrayRef> = Vec::new();
    macro_rules! col {
        ($i:expr, $t:ty, $arr:ident, $dt:expr) => {{
            let v: Vec<Option<$t>> = rows
                .iter()
                .map(|r| r.try_get::<Option<$t>, _>($i))
                .collect::<Result<_, _>>()
                .map_err(engine)?;
            arrays.push(Arc::new($arr::from(v)));
            $dt
        }};
    }
    for (i, (name, kind)) in kinds.iter().enumerate() {
        let dt = match kind {
            'o' => col!(i, bool, BooleanArray, DataType::Boolean),
            's' => col!(i, i16, Int16Array, DataType::Int16),
            'i' => col!(i, i32, Int32Array, DataType::Int32),
            'l' => col!(i, i64, Int64Array, DataType::Int64),
            'f' => col!(i, f32, Float32Array, DataType::Float32),
            'd' => col!(i, f64, Float64Array, DataType::Float64),
            'b' => {
                let v: Vec<Option<Vec<u8>>> = rows
                    .iter()
                    .map(|r| r.try_get::<Option<Vec<u8>>, _>(i))
                    .collect::<Result<_, _>>()
                    .map_err(engine)?;
                let refs: Vec<Option<&[u8]>> = v.iter().map(|o| o.as_deref()).collect();
                arrays.push(Arc::new(BinaryArray::from(refs)));
                DataType::Binary
            }
            _ => {
                let v: Vec<Option<String>> = rows
                    .iter()
                    .map(|r| r.try_get::<Option<String>, _>(i))
                    .collect::<Result<_, _>>()
                    .map_err(engine)?;
                arrays.push(Arc::new(StringArray::from(v)));
                DataType::Utf8
            }
        };
        fields.push(Field::new(name, dt, true));
    }
    let schema = with_geoarrow(&Arc::new(Schema::new(fields)), &geometry);
    let batch = RecordBatch::try_new_with_options(
        schema.clone(),
        arrays,
        &duckdb::arrow::array::RecordBatchOptions::new().with_row_count(Some(rows.len())),
    )
    .map_err(engine)?;
    Ok(Output {
        schema,
        batches: vec![batch],
        overflow,
        geometry_columns: geometry,
    })
}

/// Execute `sql` as given in the read-only transaction for `role`, with no guard. For tests that
/// prove the database's own limits hold when the guard is bypassed.
pub async fn probe(
    pool: &PgPool,
    timeout_ms: u64,
    sql: &str,
    role: Role,
) -> Result<(), QueryError> {
    let work = async {
        let mut tx = begin(pool, timeout_ms, role).await?;
        sqlx::query(sql)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_err(e, timeout_ms))?;
        let _ = tx.rollback().await;
        Ok(())
    };
    match tokio::time::timeout(Duration::from_millis(timeout_ms + 1000), work).await {
        Ok(r) => r,
        Err(_) => Err(QueryError::Timeout(timeout_ms)),
    }
}

/// Execute `sql` in a plain transaction: no READ ONLY, no `SET ROLE`, only the statement timeout.
/// What remains is the connection role's own privileges. For the role-layer proof (OUG-23).
pub async fn probe_role_only(pool: &PgPool, timeout_ms: u64, sql: &str) -> Result<(), QueryError> {
    let work = async {
        let mut tx = pool.begin().await.map_err(|e| map_err(e, timeout_ms))?;
        sqlx::query(&format!("SET LOCAL statement_timeout = {timeout_ms}"))
            .execute(&mut *tx)
            .await
            .map_err(|e| map_err(e, timeout_ms))?;
        sqlx::query(sql)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_err(e, timeout_ms))?;
        let _ = tx.rollback().await;
        Ok(())
    };
    match tokio::time::timeout(Duration::from_millis(timeout_ms + 1000), work).await {
        Ok(r) => r,
        Err(_) => Err(QueryError::Timeout(timeout_ms)),
    }
}
