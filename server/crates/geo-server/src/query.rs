//! `POST /v1/query`: model-written SQL over datasets, through the one guarded path in `geo-query`.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use geo_query::QueryError;
use geo_query::arrow::{to_ipc, to_json_rows};
use geo_query::duck::{self, Output};
use geo_registry::{Kind, NewDataset, Source};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::access::readable;
use crate::app::AppState;
use crate::auth::Host;
use crate::error::ApiError;

#[derive(Deserialize, ToSchema)]
pub struct QueryRequest {
    /// One SELECT. Datasets are tables named by ID, for example `FROM ds_wards_2022`.
    pub sql: String,
    /// Extra dataset IDs to check access for (IDs in the SQL are always checked).
    #[serde(default)]
    pub datasets: Vec<String>,
    /// `arrow` (default, Arrow IPC stream) or `json`.
    pub format: Option<String>,
    /// `true` always writes a derived dataset; `false` fails when over the row limit; unset
    /// writes a derived dataset only when the result is over the row limit.
    pub materialize: Option<bool>,
}

#[derive(Serialize, ToSchema)]
pub struct JsonResult {
    pub columns: Vec<String>,
    /// Geometry columns, as WKB hex in rows.
    pub geometry_columns: Vec<String>,
    #[schema(value_type = Vec<Object>)]
    pub rows: Vec<serde_json::Value>,
    pub row_count: usize,
}

#[derive(Serialize, ToSchema)]
pub struct Materialized {
    pub dataset_id: String,
    pub row_count: i64,
    pub expires_at: String,
}

pub(crate) fn to_api(e: QueryError, max_rows: u32, timeout_ms: u64) -> ApiError {
    let (status, detail) = match &e {
        QueryError::Rejected(_) => (StatusCode::BAD_REQUEST, None),
        QueryError::DatasetNotFound(_) => (StatusCode::NOT_FOUND, None),
        QueryError::DatasetForbidden(_) => (StatusCode::FORBIDDEN, None),
        QueryError::DatasetUnsupportedLocation(_) => (StatusCode::UNPROCESSABLE_ENTITY, None),
        QueryError::Timeout(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Some(json!({ "timeout_ms": timeout_ms })),
        ),
        QueryError::RowLimit(_) => (
            StatusCode::PAYLOAD_TOO_LARGE,
            Some(json!({ "max_rows": max_rows })),
        ),
        QueryError::EstimateTooLarge(limit) => (
            StatusCode::PAYLOAD_TOO_LARGE,
            Some(json!({ "max_estimated_rows": limit })),
        ),
        QueryError::Engine(m) => {
            tracing::warn!(error = %m, "query failed");
            (StatusCode::BAD_REQUEST, None)
        }
    };
    let msg = match &e {
        // Engine messages can name server paths; keep them out of the response.
        QueryError::Engine(m) if m.contains('/') => "The query could not be run.".to_string(),
        other => other.to_string(),
    };
    let api = ApiError::new(status, e.code(), msg);
    match detail {
        Some(d) => api.with_detail(d),
        None => api,
    }
}

/// RFC 3339 UTC timestamp `days` from now.
pub(crate) fn rfc3339_in_days(days: u32) -> String {
    let secs = SystemTime::now()
        .checked_add(Duration::from_secs(days as u64 * 86_400))
        .unwrap_or_else(SystemTime::now)
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub(crate) fn internal(e: geo_registry::RegistryError) -> ApiError {
    tracing::error!(error = %e, "registry error");
    ApiError::internal()
}

/// Run a read-only query over datasets.
#[utoipa::path(
    post,
    path = "/v1/query",
    summary = "Run a read-only query",
    request_body = QueryRequest,
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Arrow IPC stream (application/vnd.apache.arrow.stream), JSON rows, or a materialized dataset ID. Geometry columns are WKB with GeoArrow metadata."),
        (status = 400, description = "Query rejected (code query_rejected) or failed", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "A dataset belongs to another host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset", body = crate::error::ErrorEnvelope),
        (status = 413, description = "Over the row limit (code row_limit)", body = crate::error::ErrorEnvelope),
        (status = 422, description = "Dataset location not supported (code dataset_unsupported_location)", body = crate::error::ErrorEnvelope),
        (status = 504, description = "Timeout (code query_timeout)", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn query(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Json(req): Json<QueryRequest>,
) -> Result<Response, ApiError> {
    let cfg = &state.config;
    let max_rows = cfg.query_max_rows;
    let format = match req.format.as_deref() {
        None | Some("arrow") => "arrow",
        Some("json") => "json",
        Some(_) => return Err(ApiError::bad_request("format must be arrow or json.")),
    };

    let out = match run_guarded(&state, &host, &req, max_rows).await? {
        QueryOutcome::Derived(d) => {
            return Ok(Json(Materialized {
                dataset_id: d.dataset_id,
                row_count: d.row_count,
                expires_at: d.expires_at,
            })
            .into_response());
        }
        QueryOutcome::OverLimit => {
            return Err(to_api(
                QueryError::RowLimit(max_rows),
                max_rows,
                cfg.query_timeout_ms,
            ));
        }
        QueryOutcome::Rows(out) => out,
    };

    if format == "json" {
        let rows = to_json_rows(&out.schema, &out.batches)
            .map_err(|e| to_api(e, max_rows, cfg.query_timeout_ms))?;
        return Ok(Json(JsonResult {
            columns: out
                .schema
                .fields()
                .iter()
                .map(|f| f.name().clone())
                .collect(),
            geometry_columns: out.geometry_columns.clone(),
            row_count: rows.len(),
            rows,
        })
        .into_response());
    }
    let body =
        to_ipc(&out.schema, &out.batches).map_err(|e| to_api(e, max_rows, cfg.query_timeout_ms))?;
    Ok((
        [(header::CONTENT_TYPE, "application/vnd.apache.arrow.stream")],
        body,
    )
        .into_response())
}

/// A result written as a derived dataset.
#[derive(Debug)]
pub struct Derived {
    pub dataset_id: String,
    pub row_count: i64,
    pub expires_at: String,
}

/// What the guarded path produced for one query.
#[derive(Debug)]
pub enum QueryOutcome {
    /// At most `max_rows` rows, with the engine's schema and batches.
    Rows(Output),
    /// Over `max_rows` on a file dataset: the full result was written as a derived dataset.
    Derived(Derived),
    /// Over `max_rows` where nothing can be written: PostGIS (never materialized), or a file
    /// query with `materialize: false`. No rows are returned.
    OverLimit,
}

/// The one guarded path to SQL over datasets: validation, dataset access, the engine with its row
/// cap and timeout, and derived datasets. `/v1/query` and the `run_sql` tool both call it; nothing
/// else in geo-server runs request SQL.
///
/// `max_rows` is the row cap given to the engine. `/v1/query` passes `query_max_rows`; the tool
/// passes its inline limit, so the engine stops one row past it and reports `overflow`.
pub async fn run_guarded(
    state: &AppState,
    host: &str,
    req: &QueryRequest,
    max_rows: u32,
) -> Result<QueryOutcome, ApiError> {
    // Every query route (`/v1/query`, the `run_sql` tool, `/mcp`, geography matching) comes through
    // here, so the query-seconds bucket is charged in one place (OUG-19).
    if let Err(wait) = state.limits.query_allowed(host, std::time::Instant::now()) {
        return Err(ApiError::rate_limited(wait));
    }
    let started = std::time::Instant::now();
    let out = run_guarded_inner(state, host, req, max_rows).await;
    state
        .limits
        .charge_query(host, started.elapsed(), std::time::Instant::now());
    out
}

async fn run_guarded_inner(
    state: &AppState,
    host: &str,
    req: &QueryRequest,
    max_rows: u32,
) -> Result<QueryOutcome, ApiError> {
    let cfg = &state.config;
    let timeout_ms = cfg.query_timeout_ms;
    let api = |e: QueryError| to_api(e, max_rows, timeout_ms);

    let validated = geo_query::validate(&req.sql).map_err(api)?;
    let mut ids: BTreeSet<String> = validated.datasets.clone();
    for id in &req.datasets {
        ids.insert(id.clone());
    }
    if ids.is_empty() {
        return Err(api(QueryError::rejected(
            "The query must read at least one dataset, for example FROM ds_wards_2022.",
        )));
    }
    let mut records = Vec::new();
    for id in &ids {
        let d = readable(state, id, host).await?;
        if !matches!(d.kind, Kind::Vector | Kind::Points | Kind::Table)
            || !matches!(d.source, Source::Duckdb | Source::Postgis)
        {
            return Err(api(QueryError::rejected(format!(
                "Dataset {id} cannot be queried with SQL."
            ))));
        }
        // A tile function (OUG-23) is served as tiles only; it is never queried.
        if d.is_postgis_function() {
            return Err(api(QueryError::rejected(
                "A function dataset is served as tiles, not queried.",
            )));
        }
        records.push(d);
    }
    let postgis = records
        .iter()
        .filter(|d| d.source == Source::Postgis)
        .count();
    if postgis != 0 && postgis != records.len() {
        return Err(api(QueryError::rejected(
            "A query cannot mix file datasets and PostGIS datasets.",
        )));
    }
    // A query runs on one connection: legacy geo_data datasets (no connection) or one named
    // live-source connection.
    let connections: BTreeSet<Option<&str>> = records
        .iter()
        .filter(|d| d.source == Source::Postgis)
        .map(|d| d.connection.as_deref())
        .collect();
    if connections.len() > 1 {
        return Err(api(QueryError::rejected(
            "A query cannot mix PostGIS connections.",
        )));
    }
    let materialize = req.materialize;
    if postgis > 0 && materialize == Some(true) {
        return Err(api(QueryError::rejected(
            "Only file datasets can be materialized for now.",
        )));
    }

    if postgis > 0 {
        // Every live-source record's owner must still be in its connection's host scope (OUG-47),
        // not only the first one, so a mixed-owner query is refused as a whole.
        for d in records.iter().filter(|d| d.source == Source::Postgis) {
            let Some(name) = d.connection.as_deref() else {
                continue;
            };
            if !cfg.connection_serves(name, &d.owner_host) {
                tracing::error!(id = %d.id, connection = %name, "live source connection does not serve the dataset's host");
                return Err(ApiError::unavailable());
            }
        }
        // Legacy geo_data datasets run on the app's pool as geo_query_ro; a live source runs on its
        // connection's pool as that connection's login role.
        let connection = connections.iter().next().copied().flatten();
        let (pool, role) = match connection {
            None => (&state.pool, geo_query::pg::Role::GeoQueryRo),
            Some(name) => (
                state.pg.get(name).ok_or_else(ApiError::unavailable)?,
                geo_query::pg::Role::Login,
            ),
        };
        let mut mapping = HashMap::new();
        for d in &records {
            if validated.datasets.contains(&d.id) {
                let loc = match role {
                    geo_query::pg::Role::GeoQueryRo => geo_query::pg::parse_location(&d.location),
                    geo_query::pg::Role::Login => geo_query::pg::parse_table(&d.location),
                };
                mapping.insert(d.id.clone(), loc.map_err(api)?);
            }
        }
        let out = geo_query::pg::run(
            pool,
            timeout_ms,
            max_rows,
            cfg.query_max_estimated_rows,
            validated.clone(),
            &mapping,
            role,
        )
        .await
        .map_err(api)?;
        return Ok(if out.overflow {
            QueryOutcome::OverLimit
        } else {
            QueryOutcome::Rows(out)
        });
    }

    let Some(dir) = cfg.duckdb_extension_dir.as_deref() else {
        return Err(ApiError::unavailable());
    };
    let opts = duck::Options {
        extension_dir: PathBuf::from(dir),
        timeout_ms,
        max_rows,
        max_estimated_rows: cfg.query_max_estimated_rows,
    };
    let mut sets: Vec<duck::Dataset> = Vec::with_capacity(records.len());
    for d in &records {
        sets.push(duck::Dataset {
            id: d.id.clone(),
            location: crate::query_cache::local_location(state, d)
                .await
                .map_err(api)?,
        });
    }
    if materialize == Some(true) {
        return materialize_result(state, host, &opts, sets, &validated, &ids)
            .await
            .map(QueryOutcome::Derived);
    }
    let out = duck::run(&opts, sets.clone(), validated.sql())
        .await
        .map_err(api)?;
    if !out.overflow {
        return Ok(QueryOutcome::Rows(out));
    }
    if materialize == Some(false) {
        return Ok(QueryOutcome::OverLimit);
    }
    materialize_result(state, host, &opts, sets, &validated, &ids)
        .await
        .map(QueryOutcome::Derived)
}

async fn materialize_result(
    state: &AppState,
    host: &str,
    opts: &duck::Options,
    sets: Vec<duck::Dataset>,
    validated: &geo_query::Validated,
    ids: &BTreeSet<String>,
) -> Result<Derived, ApiError> {
    let cfg = &state.config;
    let api = |e: QueryError| to_api(e, cfg.query_max_rows, cfg.query_timeout_ms);
    let id = format!("ds_{}", uuid::Uuid::new_v4().simple());
    let m = duck::materialize(
        opts,
        sets,
        validated.sql(),
        PathBuf::from(&cfg.query_derived_dir),
        format!("{id}.parquet"),
    )
    .await
    .map_err(api)?;
    let has_geometry = m
        .columns
        .iter()
        .any(|(_, t)| t.to_ascii_uppercase().starts_with("GEOMETRY"));
    let expires_at = rfc3339_in_days(cfg.query_derived_ttl_days);
    let new = NewDataset {
        id: id.clone(),
        kind: if has_geometry {
            Kind::Vector
        } else {
            Kind::Table
        },
        source: Source::Duckdb,
        name: "Query result".into(),
        location: m.path.to_string_lossy().to_string(),
        geometry_ref: None,
        tiles_path: None,
        crs_source: None,
        schema: json!({ "columns": m.columns.iter().map(|(n, t)| json!({"name": n, "type": t.to_ascii_lowercase()})).collect::<Vec<_>>() }),
        provenance: json!({ "derived_from": ids, "query": validated.sql() }),
        owner_host: host.to_string(),
        expires_at: Some(expires_at.clone()),
        pinned: false,
        // geo-server owns the file; OUG-8 moves managed files to S3.
        managed: true,
        row_count: Some(m.rows),
        extent: None,
        stats: None,
    };
    if let Err(e) = geo_registry::insert(&state.pool, &new).await {
        let _ = std::fs::remove_file(&m.path);
        return Err(internal(e));
    }
    Ok(Derived {
        dataset_id: id,
        row_count: m.rows,
        expires_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_guard_maps_to_its_own_code_and_status() {
        let api = to_api(QueryError::EstimateTooLarge(42), 5000, 10_000);
        assert_eq!(api.code, "query_estimate_too_large");
        assert_eq!(api.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(api.detail, Some(json!({ "max_estimated_rows": 42 })));
        // Not the timeout's code, and not the row limit's.
        assert_ne!(api.code, "query_timeout");
        assert_ne!(api.code, "row_limit");
    }
}
