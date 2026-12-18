//! Dataset registry routes. Visibility: a host sees its own datasets and those granted to it.
//! An unknown ID is 404; an ID that exists but is not visible is 403.

use axum::Json;
use axum::extract::{FromRequest, Multipart, Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use geo_registry::{Blocker, Dataset, Kind, Removal, brief};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use utoipa::{IntoParams, ToSchema};

use crate::access::{internal, readable};
use crate::app::AppState;
use crate::auth::Host;
use crate::error::ApiError;
use crate::ingest::{self, RegisterRequest, WorkDir};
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

/// Body of the JSON branch of `POST /v1/datasets`: register a URL without copying it.
#[derive(Deserialize, ToSchema)]
pub struct UrlRegistration {
    /// `s3://` or `https://` URL under one of the server's allowed prefixes.
    pub url: String,
    /// vector, points, raster or table. It must match the data.
    pub kind: String,
    /// Free-form object; `name` (string) is shown as the dataset name.
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub ttl_days: Option<u32>,
    #[serde(default)]
    pub pinned: Option<bool>,
}

/// `201` body: the registered dataset.
#[derive(Serialize, ToSchema)]
pub struct Created {
    pub id: String,
    pub kind: String,
    /// One line, under 300 characters, no rows.
    pub brief: String,
}

/// `202` body for a large upload: poll `GET /v1/jobs/{job_id}`.
#[derive(Serialize, ToSchema)]
pub struct JobAccepted {
    pub job_id: String,
    pub status: String,
}

fn parse_metadata(raw: Option<&str>) -> Result<serde_json::Value, ApiError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(serde_json::json!({})),
        Some(s) => {
            let v: serde_json::Value = serde_json::from_str(s)
                .map_err(|_| ApiError::bad_request("metadata must be a JSON object."))?;
            if v.is_object() {
                Ok(v)
            } else {
                Err(ApiError::bad_request("metadata must be a JSON object."))
            }
        }
    }
}

fn parse_ttl(raw: Option<u32>) -> Result<Option<u32>, ApiError> {
    match raw {
        Some(0) => Err(ApiError::bad_request(
            "ttl_days must be a positive whole number.",
        )),
        other => Ok(other),
    }
}

fn bad(e: impl std::fmt::Display) -> ApiError {
    ApiError::bad_request(format!("The request could not be read: {e}"))
}

/// A multipart error keeps its own status: over the body limit is 413, anything else 400.
fn multipart_err(e: axum::extract::multipart::MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::payload_too_large("The upload is larger than GEO_MAX_UPLOAD_BYTES.")
    } else {
        ApiError::bad_request(format!("The request could not be read: {}", e.body_text()))
    }
}

/// Register a dataset from an upload (multipart), a URL (JSON) or a PostGIS source (JSON).
///
/// Multipart: a `file` part, and optional `kind`, `metadata` (JSON object), `ttl_days` and
/// `pinned`. Files above `GEO_ASYNC_THRESHOLD_BYTES` return `202` with a job to poll.
/// JSON: `{url, kind, metadata?, ttl_days?, pinned?}`. The URL is not copied.
/// JSON with `source: "postgis"`: `{source, connection, table | function, name?, max_age?}`, a
/// live table or tile function on a connection the operator configured; answers `201` with the
/// dataset.
#[utoipa::path(
    post,
    path = "/v1/datasets",
    summary = "Register a dataset from an upload, a URL or a PostGIS source",
    security(("bearer" = [])),
    request_body(content = Object, description = "multipart/form-data with a file part, application/json with a url, or application/json {source: \"postgis\", connection, table | function, name?, max_age?}"),
    responses(
        (status = 201, description = "Registered", body = Created),
        (status = 202, description = "Accepted as a background job", body = JobAccepted),
        (status = 400, description = "Request could not be read", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 413, description = "Upload larger than GEO_MAX_UPLOAD_BYTES", body = crate::error::ErrorEnvelope),
        (status = 422, description = "Unsupported kind, source, format or conversion failure", body = crate::error::ErrorEnvelope),
        (status = 503, description = "The PostGIS connection is not reachable", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    req: Request,
) -> Result<Response, ApiError> {
    let is_multipart = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.starts_with("multipart/form-data"));
    if is_multipart {
        create_upload(state, host, req).await
    } else {
        create_from_url(state, host, req).await
    }
}

async fn create_from_url(
    state: AppState,
    host: String,
    req: Request,
) -> Result<Response, ApiError> {
    let Json(value) = Json::<serde_json::Value>::from_request(req, &state)
        .await
        .map_err(bad)?;
    // A body tagged with `source` names a server-side source (only `postgis` so far); the
    // dataset itself is the answer, as before.
    if value.get("source").is_some() {
        let d = postgis_sources::register(&state, &host, value).await?;
        return Ok((StatusCode::CREATED, Json(d)).into_response());
    }
    let body: UrlRegistration = serde_json::from_value(value).map_err(bad)?;
    let declared = ingest::parse_declared(&body.kind)?;
    let url = ingest::url::check(&body.url, &state.config.allowed_source_prefixes)?;
    let reg = RegisterRequest {
        host,
        kind: Some(declared),
        metadata: parse_metadata_value(body.metadata)?,
        ttl_days: parse_ttl(body.ttl_days)?,
        pinned: body.pinned.unwrap_or(false),
    };
    let work = WorkDir::new().await?;
    let d = ingest::register_url(&state, &reg, &work, &url, declared).await?;
    Ok(created(d))
}

fn parse_metadata_value(v: Option<serde_json::Value>) -> Result<serde_json::Value, ApiError> {
    match v {
        None | Some(serde_json::Value::Null) => Ok(serde_json::json!({})),
        Some(v) if v.is_object() => Ok(v),
        Some(_) => Err(ApiError::bad_request("metadata must be a JSON object.")),
    }
}

fn created(d: Dataset) -> Response {
    let body = Created {
        brief: brief::short(&d),
        id: d.id,
        kind: d.kind.as_str().to_string(),
    };
    (StatusCode::CREATED, Json(body)).into_response()
}

async fn create_upload(state: AppState, host: String, req: Request) -> Result<Response, ApiError> {
    let max = state.config.max_upload_bytes;
    let mut parts = Multipart::from_request(req, &state).await.map_err(|e| {
        ApiError::bad_request(format!("The request could not be read: {}", e.body_text()))
    })?;
    let work = WorkDir::new().await?;
    let input = work.path().join("input");
    let mut file: Option<(u64, String)> = None;
    let (mut kind, mut metadata, mut ttl, mut pinned) = (
        None::<String>,
        None::<String>,
        None::<String>,
        None::<String>,
    );
    while let Some(mut field) = parts.next_field().await.map_err(multipart_err)? {
        match field.name().unwrap_or_default().to_string().as_str() {
            "file" => {
                if file.is_some() {
                    return Err(ApiError::bad_request("Send one file part."));
                }
                let name = field.file_name().unwrap_or("upload").to_string();
                let mut out = tokio::fs::File::create(&input)
                    .await
                    .map_err(|_| ApiError::internal())?;
                let mut total: u64 = 0;
                while let Some(chunk) = field.chunk().await.map_err(multipart_err)? {
                    total += chunk.len() as u64;
                    if total > max {
                        return Err(ApiError::payload_too_large(format!(
                            "The upload is larger than {max} bytes (GEO_MAX_UPLOAD_BYTES)."
                        )));
                    }
                    out.write_all(&chunk)
                        .await
                        .map_err(|_| ApiError::internal())?;
                }
                out.flush().await.map_err(|_| ApiError::internal())?;
                file = Some((total, name));
            }
            "kind" => kind = Some(field.text().await.map_err(multipart_err)?),
            "metadata" => metadata = Some(field.text().await.map_err(multipart_err)?),
            "ttl_days" => ttl = Some(field.text().await.map_err(multipart_err)?),
            "pinned" => pinned = Some(field.text().await.map_err(multipart_err)?),
            _ => {
                field.bytes().await.map_err(multipart_err)?;
            }
        }
    }
    let Some((size, file_name)) = file else {
        return Err(ApiError::bad_request("A file part is required."));
    };
    let declared = match kind.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(k) => Some(ingest::parse_declared(k)?),
        None => None,
    };
    let ttl_days = match ttl.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => Some(
            t.parse::<u32>()
                .map_err(|_| ApiError::bad_request("ttl_days must be a whole number."))?,
        ),
        None => None,
    };
    let reg = RegisterRequest {
        host: host.clone(),
        kind: declared,
        metadata: parse_metadata(metadata.as_deref())?,
        ttl_days: parse_ttl(ttl_days)?,
        pinned: matches!(pinned.as_deref().map(str::trim), Some("true") | Some("1")),
    };
    if size > state.config.async_threshold_bytes {
        let job_id = crate::jobs::spawn_upload(state, reg, work, input, file_name).await?;
        return Ok((
            StatusCode::ACCEPTED,
            Json(JobAccepted {
                job_id,
                status: "running".into(),
            }),
        )
            .into_response());
    }
    let d = ingest::register_upload(&state, &reg, &work, &input, &file_name).await?;
    Ok(created(d))
}
