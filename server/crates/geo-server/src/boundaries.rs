//! Boundary catalog routes: register a host-supplied reference geography, and list the catalog.
//!
//! Visibility is the same as for datasets: a host sees boundaries it owns or has been granted. A
//! parent the host cannot see is reported as "no such boundary", so its existence is not leaked.

use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::{FromRequest, Multipart, Request, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use geo_registry::boundary::{self, Boundary, BoundarySpec, NewBoundary};
use geo_registry::boundary_fetch::size_limit_text;
use geo_registry::boundary_ingest::WorkDir;
use geo_registry::boundary_register::{self, Input};
use geo_registry::{Kind, NewDataset, RegistryError, Source};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::io::AsyncWriteExt;
use utoipa::ToSchema;

use crate::app::AppState;
use crate::auth::Host;
use crate::error::ApiError;

/// The metadata of one boundary, as a host sends it. Unknown keys are refused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoundaryRequest {
    /// `bnd_<name>_<vintage>`, for example `bnd_ke_adm3_2022`.
    pub id: String,
    /// Display name. Defaults to the ID.
    pub name: Option<String>,
    /// `adm0` to `adm5`, `zcta`, `tract`, `h3:<resolution>` or `custom`.
    pub level: String,
    /// Version of the boundary, the suffix of the ID.
    pub vintage: String,
    /// The column of the file that holds the code.
    pub code_field: String,
    /// `pcode`, `geoid`, `h3` or `custom`.
    pub code_system: String,
    /// The column that holds the display name, for labels.
    pub name_field: Option<String>,
    /// Singular noun for one unit, such as `ward`.
    pub unit_label: Option<String>,
    /// The parent boundary's ID.
    pub parent: Option<String>,
    /// The column of this file that holds the parent's code. Required with `parent`.
    pub parent_code_field: Option<String>,
    /// Who published the data.
    pub source: String,
    /// The licence the data is published under. Required. GADM is refused.
    pub licence: String,
    pub min_zoom: Option<i32>,
    pub max_zoom: Option<i32>,
    /// An http, https or s3 URL to fetch the file from. Send this or a `file` part, not both.
    pub url: Option<String>,
}

/// Maps a registry error to the HTTP error shape. Storage details are logged, not returned.
pub fn api_error(e: RegistryError) -> ApiError {
    match e {
        RegistryError::Invalid(m) => ApiError::bad_request(m),
        RegistryError::Conflict(m) => ApiError::conflict(m),
        RegistryError::NotFound(m) => ApiError::not_found_with(m),
        RegistryError::TooLarge(m) => ApiError::payload_too_large(m),
        RegistryError::Unavailable(m) => ApiError::unavailable_with(m),
        RegistryError::Store(m) => {
            tracing::error!(error = %m, "managed storage failed");
            ApiError::internal()
        }
        RegistryError::Db(e) => {
            tracing::error!(error = %e, "registry database error");
            ApiError::internal()
        }
    }
}

fn too_large(max: u64) -> ApiError {
    ApiError::payload_too_large(format!(
        "boundary file is larger than {}",
        size_limit_text(max)
    ))
}

/// A body that could not be read: the size limit gives 413, anything else 400.
pub(crate) fn body_error(e: impl IntoResponse, max: u64) -> ApiError {
    if e.into_response().status() == StatusCode::PAYLOAD_TOO_LARGE {
        too_large(max)
    } else {
        ApiError::bad_request("the request body could not be read")
    }
}

/// Reads the multipart form: text parts become the metadata, the `file` part is streamed to disk
/// with a byte count, so an oversized upload stops early.
async fn read_multipart(
    req: Request,
    state: &AppState,
    work: &Path,
) -> Result<(BoundaryRequest, Option<PathBuf>), ApiError> {
    let max = state.config.boundary_max_bytes;
    let mut multipart = Multipart::from_request(req, state)
        .await
        .map_err(|e| body_error(e, max))?;
    let mut fields = Map::new();
    let mut upload = None;
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| body_error(e, max))?
    {
        let name = field.name().unwrap_or_default().to_string();
        if name == "file" {
            if upload.is_some() {
                return Err(ApiError::bad_request("send one file part"));
            }
            let ext = geo_registry::boundary_register::known_extension(
                field.file_name().unwrap_or_default(),
            );
            let path = work.join(format!("upload{ext}"));
            let mut out = tokio::fs::File::create(&path)
                .await
                .map_err(|_| ApiError::internal())?;
            let mut total = 0u64;
            while let Some(chunk) = field.chunk().await.map_err(|e| body_error(e, max))? {
                total += chunk.len() as u64;
                if total > max {
                    return Err(too_large(max));
                }
                out.write_all(&chunk)
                    .await
                    .map_err(|_| ApiError::internal())?;
            }
            out.flush().await.map_err(|_| ApiError::internal())?;
            upload = Some(path);
        } else {
            let text = field.text().await.map_err(|e| body_error(e, max))?;
            if !text.trim().is_empty() {
                fields.insert(name, Value::String(text));
            }
        }
    }
    for key in ["min_zoom", "max_zoom"] {
        if let Some(Value::String(s)) = fields.get(key).cloned() {
            let n: i32 = s.trim().parse().map_err(|_| {
                ApiError::bad_request(format!("{key} must be a whole number, got {s:?}"))
            })?;
            fields.insert(key.into(), json!(n));
        }
    }
    let body = serde_json::from_value(Value::Object(fields))
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok((body, upload))
}

fn into_new_boundary(b: BoundaryRequest, owner: String) -> NewBoundary {
    let blank = |v: Option<String>| v.filter(|s| !s.trim().is_empty());
    let name = blank(b.name).unwrap_or_else(|| b.id.clone());
    NewBoundary {
        dataset: NewDataset {
            id: b.id.clone(),
            kind: Kind::Boundary,
            source: Source::Pmtiles,
            name,
            location: String::new(),
            tiles_path: None,
            geometry_ref: None,
            crs_source: None,
            schema: json!({"columns": []}),
            provenance: json!({}),
            owner_host: owner,
            expires_at: None,
            pinned: false,
            managed: true,
            row_count: None,
            extent: None,
            stats: None,
        },
        spec: BoundarySpec {
            code_field: b.code_field,
            code_system: b.code_system,
            level: b.level,
            parent: blank(b.parent),
            parent_code_field: blank(b.parent_code_field),
            vintage: b.vintage,
            name_field: blank(b.name_field),
            unit_label: blank(b.unit_label),
            source_name: b.source,
            licence: b.licence,
            min_zoom: b.min_zoom,
            max_zoom: b.max_zoom,
            repaired_count: 0,
            geometry_location: None,
        },
    }
}

/// Register a boundary by URL or upload. The file is validated, repaired where possible, tiled,
/// stored and recorded in one go; a failure leaves nothing behind.
#[utoipa::path(
    post,
    path = "/v1/boundaries",
    summary = "Register a boundary",
    description = "Send application/json with a `url`, or multipart/form-data with a `file` part and the metadata as text parts.",
    request_body(content = Object, content_type = "application/json"),
    security(("bearer" = [])),
    responses(
        (status = 201, description = "The registered boundary", body = Object),
        (status = 400, description = "Invalid metadata, file, codes or parent", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such boundary (the parent is not visible to the host)", body = crate::error::ErrorEnvelope),
        (status = 409, description = "The ID is already registered", body = crate::error::ErrorEnvelope),
        (status = 413, description = "The file is larger than the limit", body = crate::error::ErrorEnvelope),
        (status = 503, description = "Storage or GDAL is not available, or timed out", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn register(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    req: Request,
) -> Result<(StatusCode, Json<Boundary>), ApiError> {
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let work = WorkDir::create(&state.config.scratch_dir).map_err(api_error)?;
    let (body, upload) = if content_type.starts_with("multipart/form-data") {
        read_multipart(req, &state, work.path()).await?
    } else if content_type.starts_with("application/json") {
        let axum::Json(body) = axum::Json::<BoundaryRequest>::from_request(req, &state)
            .await
            .map_err(|e| {
                if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    too_large(state.config.boundary_max_bytes)
                } else {
                    ApiError::bad_request(e.body_text())
                }
            })?;
        (body, None)
    } else {
        return Err(ApiError::bad_request(
            "send application/json with a url, or multipart/form-data with a file",
        ));
    };
    let input = match (body.url.clone().filter(|u| !u.trim().is_empty()), upload) {
        (Some(_), Some(_)) => {
            return Err(ApiError::bad_request(
                "give either a url or a file, not both",
            ));
        }
        (Some(url), None) => Input::Url(url),
        (None, Some(path)) => Input::File(path),
        (None, None) => {
            return Err(ApiError::bad_request(
                "give a url, or a file part named file",
            ));
        }
    };
    let nb = into_new_boundary(body, host);
    let config = state.config.register_config();
    let record = boundary_register::register(
        &state.pool,
        state.store.as_ref(),
        &config,
        nb,
        input,
        work.path(),
    )
    .await
    .map_err(api_error)?;
    Ok((StatusCode::CREATED, Json(record)))
}

/// One line per boundary the host can see.
#[derive(Debug, Serialize, ToSchema)]
pub struct BoundaryLines {
    pub boundaries: Vec<BoundaryLine>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BoundaryLine {
    pub id: String,
    /// One line: `<id>: <count> <units>, code=<field>, parent=<parent or none>`.
    pub brief: String,
}

/// The boundary catalog, one brief line per geography, for briefs and prompts.
#[utoipa::path(
    get,
    path = "/v1/boundaries",
    summary = "List boundaries",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "One brief line per visible boundary", body = BoundaryLines),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
) -> Result<Json<BoundaryLines>, ApiError> {
    let found = boundary::list(&state.pool, &host)
        .await
        .map_err(api_error)?;
    Ok(Json(BoundaryLines {
        boundaries: found
            .iter()
            .map(|b| BoundaryLine {
                id: b.dataset.id.clone(),
                brief: boundary::brief_line(b),
            })
            .collect(),
    }))
}
