//! `POST /v1/projections`: registers a file a host computed. geo-server checks the file against
//! the projection contract (docs/projection-contract.md) and registers it. It never computes a
//! projection.

use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Component, Path, PathBuf};

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{SecondsFormat, TimeDelta, Utc};
use geo_projection::{
    Limits, RegisterProjectionInput, Summary, Violation, detect_format, read_join_keys, read_table,
    validate,
};
use geo_registry::{Dataset, Kind, NewDataset, RegistryError, Source};
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::access::readable;
use crate::app::AppState;
use crate::auth::Host;
use crate::config::Config;
use crate::error::ApiError;
use crate::projection_source::check_url;

#[derive(Serialize, ToSchema)]
pub struct RegisterResponse {
    /// The new `proj_` dataset ID.
    pub id: String,
    /// Periods, scenarios, row count, share with intervals and columns.
    #[schema(value_type = Object)]
    pub summary: Summary,
}

const UNSUPPORTED_STORAGE: &str = "geometry_ref storage not supported yet";

fn internal(e: impl std::fmt::Display) -> ApiError {
    tracing::error!(error = %e, "projection registration failed");
    ApiError::internal()
}

/// 400 for a file that breaks the contract, with the list of violations in `detail`.
fn violations_error(message: &str, violations: Vec<Violation>) -> ApiError {
    ApiError::bad_request(message).with_detail(json!({ "violations": violations }))
}

/// The canonical local path of a geometry_ref dataset. Only local files under
/// `GEO_LOCAL_DATA_DIR` are read; anything else answers 400 until OUG-8 adds storage.
fn local_geometry_path(config: &Config, d: &Dataset) -> Result<PathBuf, ApiError> {
    if !matches!(d.kind, Kind::Vector | Kind::Points) {
        return Err(ApiError::bad_request(
            "geometry_ref must be a vector, points or boundary dataset.",
        ));
    }
    let root = config
        .local_data_dir
        .as_ref()
        .ok_or_else(|| ApiError::bad_request(UNSUPPORTED_STORAGE))?;
    if d.source != Source::Duckdb || d.location.contains("://") {
        return Err(ApiError::bad_request(UNSUPPORTED_STORAGE));
    }
    let outside = || ApiError::bad_request("geometry_ref location is outside the data root");
    let location = Path::new(&d.location);
    if location
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(outside());
    }
    let root = root.canonicalize().map_err(internal)?;
    let candidate = if location.is_absolute() {
        location.to_path_buf()
    } else {
        root.join(location)
    };
    let path = candidate
        .canonicalize()
        .map_err(|_| ApiError::bad_request("geometry_ref file cannot be read"))?;
    if !path.starts_with(&root) {
        return Err(outside());
    }
    Ok(path)
}

/// A registry error as an API error: a join the catalog rejects is the caller's problem.
fn registry_error(e: RegistryError) -> ApiError {
    match e {
        RegistryError::Invalid(m) => ApiError::bad_request(m),
        RegistryError::NotFound(m) => ApiError::not_found_with(m),
        other => internal(other),
    }
}

/// The codes of a boundary from the catalog, and the geometry_ref the registry stores for it.
/// `join_key` must be the boundary's code field.
async fn boundary_codes(
    state: &AppState,
    boundary: &Dataset,
    join_key: &str,
) -> Result<(HashSet<String>, Value), ApiError> {
    let spec = geo_registry::boundary::get(&state.pool, &boundary.id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::not_found_with("no such boundary"))?
        .spec;
    if join_key != spec.code_field {
        return Err(ApiError::bad_request(format!(
            "join_key must be the boundary's code field {}, got {join_key:?}",
            spec.code_field
        )));
    }
    let codes = geo_registry::boundary::codes_of(&state.pool, &boundary.id)
        .await
        .map_err(internal)?;
    Ok((
        codes.into_iter().collect(),
        json!({ "boundary": boundary.id, "join_key": join_key }),
    ))
}

/// The `join_key` values of a local GeoParquet file, read through Arrow (no SQL).
async fn local_join_keys(
    path: PathBuf,
    join_key: String,
    limits: Limits,
) -> Result<HashSet<String>, ApiError> {
    tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(&path).map_err(|e| {
            vec![Violation::new(format!(
                "the geometry_ref file could not be opened: {e}"
            ))]
        })?;
        read_join_keys(file, &join_key, limits)
    })
    .await
    .map_err(internal)?
    .map_err(|v| {
        violations_error(
            "The geometry_ref file could not be read for its join key.",
            v,
        )
    })
}

/// Register a projection file a host published at `url`, joined to a geometry_ref dataset.
/// Writes the Parquet copy under the managed prefix. Managed storage is required: `/v1/query`
/// reads the projection from this copy.
async fn store_copy(state: &AppState, id: &str, parquet: &[u8]) -> Result<String, ApiError> {
    let path = std::env::temp_dir().join(format!("{id}.parquet"));
    std::fs::write(&path, parquet).map_err(internal)?;
    let key = format!("{}{id}/data.parquet", geo_registry::MANAGED_PREFIX);
    let stored = state.store.put_file(&key, &path).await;
    let _ = std::fs::remove_file(&path);
    stored.map_err(|e| {
        if e == geo_registry::NO_FILE_STORE {
            ApiError::unavailable_with(geo_registry::NOT_CONFIGURED)
        } else {
            tracing::error!(error = %e, "could not store the projection copy");
            ApiError::internal()
        }
    })
}

#[utoipa::path(
    post,
    path = "/v1/projections",
    summary = "Register a projection",
    request_body(content = Object, description = "{ url, geometry_ref: { dataset_id }, join_key, units, ttl_days?, pinned?, provenance: { method, parameters?, input_dataset_versions?, run_reference? } }"),
    security(("bearer" = [])),
    responses(
        (status = 201, description = "Registered: the dataset ID and its summary", body = RegisterResponse),
        (status = 400, description = "Invalid request, a file that breaks the contract, or an unsupported source", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "The geometry_ref dataset is not visible to this host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such geometry_ref dataset", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn register(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    body: Bytes,
) -> Result<(StatusCode, Json<RegisterResponse>), ApiError> {
    let input: RegisterProjectionInput = serde_json::from_slice(&body)
        .map_err(|e| ApiError::bad_request(format!("invalid request body: {e}")))?;
    input.check_shape().map_err(ApiError::bad_request)?;

    let ttl_days = input.ttl_days.unwrap_or(state.config.projection_ttl_days);
    if ttl_days > state.config.projection_ttl_max_days {
        return Err(ApiError::bad_request(format!(
            "ttl_days must be at most {}",
            state.config.projection_ttl_max_days
        )));
    }
    let url = input.url.as_deref().unwrap_or_default().trim().to_string();
    check_url(&url).map_err(|e| ApiError::bad_request(format!("url rejected: {e}")))?;

    let geometry = readable(&state, &input.geometry_ref.dataset_id, &host).await?;
    let limits = Limits {
        max_bytes: state.config.projection_max_bytes,
        max_rows: state.config.projection_max_rows,
    };
    let join_key = input.join_key.trim().to_string();
    let (ids, geometry_ref) = if geometry.kind == Kind::Boundary {
        boundary_codes(&state, &geometry, &join_key).await?
    } else {
        let path = local_geometry_path(&state.config, &geometry)?;
        let ids = local_join_keys(path, join_key.clone(), limits).await?;
        let geometry_ref = json!({ "dataset_id": geometry.id, "join_key": join_key });
        (ids, geometry_ref)
    };

    let bytes = state
        .projections
        .fetch(&url, limits.max_bytes)
        .await
        .map_err(|e| ApiError::bad_request(format!("url could not be fetched: {e}")))?;
    let (mut summary, table_samples, numeric_stats, parquet) =
        tokio::task::spawn_blocking(move || {
            let format = detect_format(&bytes);
            let table = read_table(Cursor::new(bytes), format, limits)?;
            let summary = validate(&table, &ids)?;
            // A copy the query engine can read; a failure here is the server's, not the file's.
            let parquet = table.to_parquet();
            Ok::<_, Vec<Violation>>((summary, table.samples(5), table.numeric_stats(), parquet))
        })
        .await
        .map_err(internal)?
        .map_err(|v| violations_error("The file does not match the projection contract.", v))?;
    let parquet = parquet.map_err(|e| {
        tracing::error!(error = %e, "could not write the projection as Parquet");
        ApiError::internal()
    })?;

    let units = input.units.trim().to_string();
    summary.set_units(&units);
    let delta = TimeDelta::try_days(i64::from(ttl_days))
        .ok_or_else(|| ApiError::bad_request("ttl_days is too large"))?;
    let expires_at = (Utc::now() + delta).to_rfc3339_opts(SecondsFormat::Secs, true);

    let id = format!("proj_{}", uuid::Uuid::new_v4().simple());
    // Keep a Parquet copy in managed storage so /v1/query can read the projection.
    let location = store_copy(&state, &id, &parquet).await?;
    let record = NewDataset {
        id: id.clone(),
        kind: Kind::Projection,
        source: Source::Duckdb,
        name: format!("Projection: {}", input.provenance.method.trim()),
        location,
        geometry_ref: Some(geometry_ref),
        tiles_path: None,
        crs_source: geometry.crs_source.clone(),
        schema: json!({ "columns": summary.columns }),
        provenance: {
            // The file is read from the stored copy; the URL it came from is kept as provenance.
            let mut p = serde_json::to_value(&input.provenance).map_err(internal)?;
            if let Some(o) = p.as_object_mut() {
                o.insert("source_url".into(), json!(url));
            }
            p
        },
        owner_host: host,
        expires_at: Some(expires_at),
        pinned: input.pinned.unwrap_or(false),
        managed: true,
        row_count: Some(summary.row_count as i64),
        extent: None,
        stats: Some(json!({ "samples": table_samples, "columns": numeric_stats })),
    };
    geo_registry::insert(&state.pool, &record)
        .await
        .map_err(registry_error)?;
    Ok((StatusCode::CREATED, Json(RegisterResponse { id, summary })))
}
