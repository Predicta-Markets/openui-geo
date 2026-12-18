//! Dataset registry routes. Visibility: a host sees its own datasets and those granted to it.
//! An unknown ID is 404; an ID that exists but is not visible is 403.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use geo_registry::{Blocker, Dataset, Kind, Removal, brief};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::access::{internal, readable};
use crate::app::AppState;
use crate::auth::Host;
use crate::error::ApiError;
use crate::postgis_sources;

#[derive(Serialize, ToSchema)]
pub struct DatasetList {
    /// Dataset records (see the design doc, data model).
    #[schema(value_type = Vec<Object>)]
    pub datasets: Vec<Dataset>,
}

#[derive(Deserialize, IntoParams)]
pub struct ListQuery {
    /// One of vector, points, raster, table, projection, boundary.
    pub kind: Option<String>,
    /// Narrow to datasets owned by this host.
    pub host: Option<String>,
}

#[derive(Deserialize, IntoParams)]
pub struct BriefQuery {
    /// `short` (default) or `full`.
    pub detail: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct ShortBrief {
    pub id: String,
    /// One line, under 300 characters, no rows.
    pub brief: String,
}

async fn owned(state: &AppState, id: &str, host: &str) -> Result<Dataset, ApiError> {
    let d = readable(state, id, host).await?;
    if d.owner_host == host {
        Ok(d)
    } else {
        Err(ApiError::forbidden())
    }
}

/// List the datasets this host owns or has been granted.
#[utoipa::path(
    get,
    path = "/v1/datasets",
    summary = "List datasets",
    params(ListQuery),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Visible datasets", body = DatasetList),
        (status = 400, description = "Unknown kind", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Query(q): Query<ListQuery>,
) -> Result<Json<DatasetList>, ApiError> {
    let kind = match q.kind.as_deref() {
        None => None,
        Some(k) => Some(Kind::parse(k).ok_or_else(|| {
            ApiError::bad_request(
                "kind must be one of vector, points, raster, table, projection, boundary.",
            )
        })?),
    };
    let datasets = geo_registry::list(&state.pool, &host, kind, q.host.as_deref())
        .await
        .map_err(internal)?;
    Ok(Json(DatasetList { datasets }))
}

/// One dataset record.
#[utoipa::path(
    get,
    path = "/v1/datasets/{id}",
    summary = "Get a dataset",
    params(("id" = String, Path, description = "Dataset ID")),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The dataset record", body = Object),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "Dataset belongs to another host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn get_one(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Path(id): Path<String>,
) -> Result<Json<Dataset>, ApiError> {
    Ok(Json(readable(&state, &id, &host).await?))
}

/// Register a dataset from a server-side source. Only `source: "postgis"` exists so far: a table
/// or a tile function on a connection the operator configured. The body never carries a URL.
#[utoipa::path(
    post,
    path = "/v1/datasets",
    summary = "Register a dataset",
    request_body(content = Object, description = "{source: \"postgis\", connection, table | function, name?, max_age?}"),
    security(("bearer" = [])),
    responses(
        (status = 201, description = "The registered dataset", body = Object),
        (status = 400, description = "Bad body, unknown connection, or the connection's role or object is refused", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 503, description = "The PostGIS connection is not reachable", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn register(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    axum::Json(body): axum::Json<serde_json::Value>,
) -> Result<(StatusCode, Json<Dataset>), ApiError> {
    let d = postgis_sources::register(&state, &host, body).await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Delete a dataset. Owner only.
#[utoipa::path(
    delete,
    path = "/v1/datasets/{id}",
    summary = "Delete a dataset",
    params(("id" = String, Path, description = "Dataset ID")),
    security(("bearer" = [])),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "Not the owner", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset", body = crate::error::ErrorEnvelope),
        (status = 409, description = "Still needed: a boundary has children, or a dataset references it", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn delete_one(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    owned(&state, &id, &host).await?;
    match geo_registry::remove(&state.pool, state.store.as_ref(), &id, false)
        .await
        .map_err(internal)?
    {
        Removal::Removed => Ok(StatusCode::NO_CONTENT),
        Removal::Missing => Err(ApiError::dataset_not_found()),
        Removal::Blocked(Blocker::Children) => Err(ApiError::conflict(
            "boundary has child boundaries; delete them first.",
        )),
        Removal::Blocked(Blocker::Referenced) => Err(ApiError::conflict(
            "boundary is referenced by a dataset; delete that dataset first.",
        )),
    }
}

/// Pin a dataset so expiry never removes it. Owner only.
#[utoipa::path(
    post,
    path = "/v1/datasets/{id}/pin",
    summary = "Pin a dataset",
    params(("id" = String, Path, description = "Dataset ID")),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The pinned dataset", body = Object),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "Not the owner", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn pin(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Path(id): Path<String>,
) -> Result<Json<Dataset>, ApiError> {
    owned(&state, &id, &host).await?;
    let d = geo_registry::set_pinned(&state.pool, &id, true)
        .await
        .map_err(internal)?
        .ok_or_else(ApiError::dataset_not_found)?;
    Ok(Json(d))
}

/// A short (default) or full brief of a dataset, for prompts and tools.
#[utoipa::path(
    get,
    path = "/v1/datasets/{id}/brief",
    summary = "Dataset brief",
    params(("id" = String, Path, description = "Dataset ID"), BriefQuery),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Short brief ({id, brief}) or full brief", body = Object),
        (status = 400, description = "Unknown detail", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "Dataset belongs to another host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn brief(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Path(id): Path<String>,
    Query(q): Query<BriefQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let full = match q.detail.as_deref() {
        None | Some("short") => false,
        Some("full") => true,
        Some(_) => return Err(ApiError::bad_request("detail must be short or full.")),
    };
    let d = readable(&state, &id, &host).await?;
    let v = if full {
        serde_json::to_value(brief::full(&d))
    } else {
        serde_json::to_value(ShortBrief {
            id: d.id.clone(),
            brief: brief::short(&d),
        })
    };
    v.map(Json).map_err(|_| ApiError::internal())
}
