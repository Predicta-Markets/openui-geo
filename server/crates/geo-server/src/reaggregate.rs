//! Reaggregate a file dataset from one boundary to another through a crosswalk (OUG-31).
//!
//! The dataset must be keyed to `from` (its `geometry_ref`). Counts are summed (`sum`), rates take
//! the area-weighted mean (`mean`, area crosswalks only). The result is a new managed dataset keyed
//! to `to`, flagged `estimated: true`, with the method and crosswalk in provenance. The model never
//! sees the rows: it gets the dataset ID.

use std::collections::BTreeMap;
use std::path::PathBuf;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use geo_query::duck::{self, CrosswalkRow, Method, ReaggregateSpec};
use geo_registry::crosswalk::{self, Crosswalk, NewCrosswalk};
use geo_registry::{Kind, NewDataset, Source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::access::readable;
use crate::app::AppState;
use crate::auth::Host;
use crate::boundaries::api_error;
use crate::crosswalks::visible_boundary;
use crate::error::ApiError;
use crate::query::{internal, rfc3339_in_days, to_api};

/// The reaggregation request. Unknown keys are refused.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReaggregateRequest {
    /// A file dataset keyed to `from` through its `geometry_ref`.
    pub dataset: String,
    /// The boundary the dataset is keyed to now.
    pub from: String,
    /// The boundary to move the values to.
    pub to: String,
    /// A crosswalk to use. Omit it to use the area crosswalk for the pair (computed when missing).
    pub crosswalk: Option<String>,
    /// `sum` for counts, `mean` for rates (area crosswalks only).
    pub method: String,
    /// Numeric columns to reaggregate. Omit it to use every numeric column except the key.
    pub columns: Option<Vec<String>>,
}

/// The result: the new dataset and how it was estimated.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReaggregateResponse {
    pub dataset_id: String,
    pub row_count: i64,
    pub expires_at: String,
    /// Always true: the values are estimates.
    pub estimated: bool,
    /// The label to show, such as `Estimated (area-weighted)`.
    pub label: String,
    pub method: String,
    pub crosswalk: String,
    /// Source rows whose key has no crosswalk row.
    pub unmatched: i64,
    /// Per column: the part of the source values that landed in no target.
    pub uncovered: BTreeMap<String, f64>,
}

const MAX_ROWS: i64 = crosswalk::MAX_ROWS as i64;

pub(crate) fn unprocessable(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "unprocessable", message)
}

/// The numeric SQL types a value column may have, as the registry records them.
pub(crate) fn is_numeric(ty: &str) -> bool {
    let t = ty.trim().to_ascii_lowercase();
    if t.starts_with("decimal") || t.starts_with("numeric") {
        return true;
    }
    matches!(
        t.as_str(),
        "tinyint"
            | "smallint"
            | "integer"
            | "int"
            | "bigint"
            | "hugeint"
            | "utinyint"
            | "usmallint"
            | "uinteger"
            | "ubigint"
            | "uhugeint"
            | "float"
            | "real"
            | "double"
    )
}

/// Ensures the host has an area crosswalk for the pair, computing and registering it when missing.
async fn area_for_pair(
    state: &AppState,
    host: &str,
    from: &str,
    to: &str,
) -> Result<Crosswalk, ApiError> {
    if let Some(cw) = crosswalk::find_latest(&state.pool, host, from, to, "area")
        .await
        .map_err(api_error)?
    {
        return Ok(cw);
    }
    let area = crate::crosswalks::area_weights(state, host, from, to).await?;
    let nc = NewCrosswalk {
        id: crosswalk::new_id(),
        owner_host: host.to_string(),
        from_boundary: from.to_string(),
        to_boundary: to.to_string(),
        weights: "area".into(),
        approximate: true,
        zoom: Some(area.zoom),
        rows: area.rows,
    };
    crosswalk::insert(&state.pool, &nc).await.map_err(api_error)
}

/// Runs the reaggregation over `rows` (crosswalk rows the caller has already loaded or built) and
/// writes the result as Parquet under the derived directory. It writes no dataset row: the caller
/// registers the result, or removes the file when it refuses it. Shared by the crosswalk roll-up
/// and the parent-link roll-up of boundaries (OUG-32).
pub(crate) async fn write_derived(
    state: &AppState,
    d: &geo_registry::Dataset,
    rows: Vec<CrosswalkRow>,
    spec: ReaggregateSpec,
    file_name: &str,
) -> Result<duck::Reaggregated, ApiError> {
    let cfg = &state.config;
    let Some(dir) = cfg.duckdb_extension_dir.as_deref() else {
        return Err(ApiError::unavailable());
    };
    let opts = duck::Options {
        extension_dir: PathBuf::from(dir),
        timeout_ms: cfg.query_timeout_ms,
        max_rows: cfg.query_max_rows,
        max_estimated_rows: cfg.query_max_estimated_rows,
    };
    let api = |e: geo_query::QueryError| to_api(e, cfg.query_max_rows, cfg.query_timeout_ms);
    let location = crate::query_cache::local_location(state, d)
        .await
        .map_err(api)?;
    duck::reaggregate(
        &opts,
        duck::Dataset {
            id: d.id.clone(),
            location,
        },
        rows,
        spec,
        PathBuf::from(&cfg.query_derived_dir),
        file_name.to_string(),
    )
    .await
    .map_err(api)
}

/// Reaggregate a file dataset through a crosswalk and register the estimated result.
#[utoipa::path(
    post,
    path = "/v1/geographies/reaggregate",
    summary = "Move a dataset to another geography",
    description = "Sums counts and takes area-weighted means of rates through a crosswalk. The result is a new dataset keyed to the target boundary, flagged estimated.",
    request_body = ReaggregateRequest,
    security(("bearer" = [])),
    responses(
        (status = 201, description = "The estimated dataset", body = ReaggregateResponse),
        (status = 400, description = "Invalid request, method or crosswalk", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset, boundary or crosswalk", body = crate::error::ErrorEnvelope),
        (status = 413, description = "The crosswalk is over the row limit", body = crate::error::ErrorEnvelope),
        (status = 422, description = "The dataset cannot be reaggregated this way (not a local file, not keyed to from, non-numeric column, or a mean without areas)", body = crate::error::ErrorEnvelope),
        (status = 503, description = "DuckDB or GDAL is not available, or timed out", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn reaggregate(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Json(req): Json<ReaggregateRequest>,
) -> Result<(StatusCode, Json<ReaggregateResponse>), ApiError> {
    let out = run(&state, &host, req).await?;
    Ok((StatusCode::CREATED, Json(out)))
}

/// Reaggregate for `host`. The HTTP route and the `reaggregate` LLM tool both call this, so they
/// give the same results and the same errors.
pub(crate) async fn run(
    state: &AppState,
    host: &str,
    req: ReaggregateRequest,
) -> Result<ReaggregateResponse, ApiError> {
    let method = match req.method.as_str() {
        "sum" => Method::Sum,
        "mean" => Method::Mean,
        _ => return Err(ApiError::bad_request("method must be sum or mean")),
    };
    let d = readable(state, &req.dataset, host).await?;
    if d.source != Source::Duckdb || d.location.contains("://") {
        return Err(unprocessable(
            "Only file datasets can be reaggregated for now.",
        ));
    }
    if !matches!(d.kind, Kind::Vector | Kind::Points | Kind::Table) {
        return Err(unprocessable(format!(
            "Dataset {} cannot be reaggregated.",
            req.dataset
        )));
    }
    let geometry_ref = d
        .geometry_ref
        .as_ref()
        .ok_or_else(|| unprocessable("The dataset has no boundary to reaggregate from."))?;
    let keyed_to = geometry_ref
        .get("boundary")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if keyed_to != req.from {
        return Err(unprocessable(format!(
            "The dataset is keyed to {keyed_to}, not {}.",
            req.from
        )));
    }
    let key = geometry_ref
        .get("join_key")
        .and_then(Value::as_str)
        .ok_or_else(|| unprocessable("The dataset's geometry_ref has no join_key."))?
        .to_string();

    visible_boundary(state, &req.from, host).await?;
    // The result is keyed to `to`, so its key column is `to`'s code field: that is the column
    // layers and joins look for (`geometry_ref.join_key`), whatever the source key was called.
    let out_key = visible_boundary(state, &req.to, host)
        .await?
        .spec
        .code_field;

    let schema_cols: Vec<(String, String)> = d
        .schema
        .get("columns")
        .and_then(Value::as_array)
        .map(|cols| {
            cols.iter()
                .filter_map(|c| {
                    Some((
                        c.get("name")?.as_str()?.to_string(),
                        c.get("type")?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let type_of = |name: &str| {
        schema_cols
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, t)| t.clone())
    };
    if type_of(&key).is_none() {
        return Err(unprocessable(format!(
            "The join key {key} is not a column of the dataset."
        )));
    }
    let columns: Vec<String> = match &req.columns {
        Some(requested) => {
            for c in requested {
                match type_of(c) {
                    None => {
                        return Err(unprocessable(format!(
                            "Column {c:?} is not a column of the dataset."
                        )));
                    }
                    Some(t) if !is_numeric(&t) => {
                        return Err(unprocessable(format!(
                            "Column {c} is not numeric and cannot be reaggregated."
                        )));
                    }
                    Some(_) => {}
                }
            }
            let mut seen = std::collections::BTreeSet::new();
            if let Some(c) = requested.iter().find(|c| !seen.insert(c.as_str())) {
                return Err(unprocessable(format!("Column {c} is named twice.")));
            }
            requested.clone()
        }
        None => schema_cols
            .iter()
            .filter(|(n, t)| *n != key && is_numeric(t))
            .map(|(n, _)| n.clone())
            .collect(),
    };
    if columns.is_empty() {
        return Err(unprocessable(
            "The dataset has no numeric columns to reaggregate.",
        ));
    }
    if columns.contains(&key) {
        return Err(unprocessable("The key column cannot be reaggregated."));
    }
    if columns.contains(&out_key) {
        return Err(unprocessable(format!(
            "Column {out_key} has the name of the target boundary's code field, which the result is keyed by. Leave it out of columns."
        )));
    }
    if let Some(c) = columns
        .iter()
        .find(|c| c.as_str() == duck::REAGGREGATE_RESERVED)
    {
        return Err(unprocessable(format!(
            "Column {c} has a name reserved for the reaggregation. Leave it out of columns."
        )));
    }

    let cw = match &req.crosswalk {
        Some(id) => {
            crosswalk::validate_id(id).map_err(api_error)?;
            let cw = crosswalk::get(&state.pool, id)
                .await
                .map_err(api_error)?
                .filter(|c| crosswalk::can_read(c, host))
                .ok_or_else(|| ApiError::not_found_with("no such crosswalk"))?;
            if cw.from_boundary != req.from || cw.to_boundary != req.to {
                return Err(unprocessable(
                    "The crosswalk links other boundaries than the request's from and to.",
                ));
            }
            cw
        }
        None => area_for_pair(state, host, &req.from, &req.to).await?,
    };
    if method == Method::Mean && cw.weights != "area" {
        return Err(unprocessable(
            "A mean needs overlap areas, which only area crosswalks carry. Use sum, or an area crosswalk.",
        ));
    }

    let rows: Vec<CrosswalkRow> = crosswalk::weights_of(&state.pool, &cw.id, MAX_ROWS + 1)
        .await
        .map_err(api_error)?
        .into_iter()
        .map(|r| CrosswalkRow {
            from_code: r.from_code,
            to_code: r.to_code,
            weight: r.weight,
            overlap: r.overlap,
        })
        .collect();
    if rows.len() as i64 > MAX_ROWS {
        return Err(ApiError::payload_too_large(format!(
            "The crosswalk has more than {MAX_ROWS} rows."
        )));
    }

    let id = format!("ds_{}", uuid::Uuid::new_v4().simple());
    let spec = ReaggregateSpec {
        key: key.clone(),
        out_key: out_key.clone(),
        columns: columns.clone(),
        method,
    };
    let out = write_derived(state, &d, rows, spec, &format!("{id}.parquet")).await?;
    let cfg = &state.config;

    let label = crosswalk::label(&cw.weights).to_string();
    let uncovered: BTreeMap<String, f64> = out.uncovered.iter().cloned().collect();
    let mut out_columns = vec![json!({"name": out_key, "type": "varchar"})];
    out_columns.extend(columns.iter().map(|c| json!({"name": c, "type": "double"})));
    let expires_at = rfc3339_in_days(cfg.query_derived_ttl_days);
    let new = NewDataset {
        id: id.clone(),
        kind: Kind::Table,
        source: Source::Duckdb,
        name: format!("{} reaggregated to {}", d.name, req.to),
        location: out.path.to_string_lossy().to_string(),
        geometry_ref: Some(json!({"boundary": req.to, "join_key": out_key})),
        tiles_path: None,
        crs_source: None,
        schema: json!({
            "columns": out_columns,
            "estimated": true,
            "method": method.as_str(),
        }),
        provenance: json!({
            "derived_from": d.id,
            "crosswalk": cw.id,
            "weights": cw.weights,
            "method": method.as_str(),
            "estimated": true,
            "label": label,
            "approximate": cw.approximate,
            "zoom": cw.zoom,
            "unmatched": out.unmatched,
            "uncovered": uncovered,
        }),
        owner_host: host.to_string(),
        expires_at: Some(expires_at.clone()),
        pinned: false,
        managed: true,
        row_count: Some(out.rows),
        extent: None,
        stats: None,
    };
    // `insert` checks the geometry_ref against the `to` boundary (join_key is its code field).
    if let Err(e) = geo_registry::insert(&state.pool, &new).await {
        let _ = std::fs::remove_file(&out.path);
        return Err(internal(e));
    }
    Ok(ReaggregateResponse {
        dataset_id: id,
        row_count: out.rows,
        expires_at,
        estimated: true,
        label,
        method: method.as_str().to_string(),
        crosswalk: cw.id,
        unmatched: out.unmatched,
        uncovered,
    })
}
