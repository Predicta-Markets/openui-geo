//! Boundary catalog routes: register a host-supplied reference geography, and list the catalog.
//!
//! Visibility is the same as for datasets: a host sees boundaries it owns or has been granted. A
//! parent the host cannot see is reported as "no such boundary", so its existence is not leaked.

use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::{FromRequest, Multipart, Path as AxumPath, Request, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use geo_query::duck::{CrosswalkRow, Method, ReaggregateSpec};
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
use crate::crosswalks::visible_boundary;
use crate::error::ApiError;
use crate::query::{internal, rfc3339_in_days};
use crate::reaggregate::{is_numeric, unprocessable, write_derived};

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
    /// The first zoom at which the boundary's tiles show (catalog default 0).
    pub min_zoom: i32,
    /// The last zoom at which the boundary's tiles show (catalog default 12).
    pub max_zoom: i32,
    /// The column of the boundary's file that holds the code.
    pub code_field: String,
    /// The column that holds the display name, or null when the catalog has none.
    pub name_field: Option<String>,
    /// The parent boundary's ID, or null for the top level.
    pub parent: Option<String>,
    /// The boundary's version.
    pub vintage: String,
    /// The display title of the level, the plural of its unit label, such as `Wards`.
    pub level_title: String,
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
                min_zoom: b.spec.min_zoom.unwrap_or(boundary::DEFAULT_MIN_ZOOM),
                max_zoom: b.spec.max_zoom.unwrap_or(boundary::DEFAULT_MAX_ZOOM),
                code_field: b.spec.code_field.clone(),
                name_field: b.spec.name_field.clone(),
                parent: b.spec.parent.clone(),
                vintage: b.spec.vintage.clone(),
                level_title: boundary::level_title(b),
            })
            .collect(),
    }))
}

/// The roll-up request: a file dataset keyed to a finer boundary, and the counts to sum up.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RollupRequest {
    /// A file dataset keyed to `from` through its `geometry_ref`.
    pub dataset: String,
    /// The finest boundary the dataset is keyed to. It must descend from the path's boundary.
    pub from: String,
    /// Numeric count columns to sum up to the coarse boundary. Rates are not rolled up.
    pub columns: Vec<String>,
}

/// The roll-up result: a new dataset keyed to the coarse boundary, holding exact sums of its units.
#[derive(Debug, Serialize, ToSchema)]
pub struct RollupResponse {
    pub dataset_id: String,
    pub row_count: i64,
    pub expires_at: String,
    /// Always `Rolled up`: exact sums of the parent links, not an estimate.
    pub label: String,
    /// Always `parent_sum`.
    pub method: String,
    /// The finest boundary the values came from.
    pub from: String,
    /// The boundary the values are keyed to now (the path's `{id}`).
    pub to: String,
}

/// Roll a file dataset up from a finer boundary to a coarser one by parent links (OUG-32). Counts
/// are summed exactly. No crosswalk is stored; the result is a derived dataset labelled `Rolled up`.
///
/// Refused with 422, before any row is written, when the dataset is projected, is not keyed to
/// `from`, when `from` does not descend from `{id}`, when the vintages differ, or when a column is
/// not numeric. A roll-up with a source key that has no parent link is refused after the engine
/// has run, and its file is removed, so no dataset row is left behind.
#[utoipa::path(
    post,
    path = "/v1/boundaries/{id}/rollup",
    summary = "Roll a dataset up to a coarser boundary",
    description = "Sums counts from a finer boundary to its parent boundary through the parent links of the catalog. The result is a derived dataset keyed to the coarse boundary, labelled Rolled up.",
    request_body = RollupRequest,
    security(("bearer" = [])),
    params(("id" = String, Path, description = "The coarse boundary's ID")),
    responses(
        (status = 201, description = "The rolled-up dataset", body = RollupResponse),
        (status = 400, description = "Invalid request", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such boundary or dataset", body = crate::error::ErrorEnvelope),
        (status = 422, description = "The dataset cannot be rolled up this way (projected, not keyed to from, from does not descend from the boundary, vintage mismatch, non-numeric column, or unmatched source codes)", body = crate::error::ErrorEnvelope),
        (status = 503, description = "DuckDB is not available, or timed out", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn rollup(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RollupRequest>,
) -> Result<(StatusCode, Json<RollupResponse>), ApiError> {
    let fine = visible_boundary(&state, &req.from, &host).await?;
    let coarse = visible_boundary(&state, &id, &host).await?;
    if !boundary::is_ancestor(&state.pool, &req.from, &id)
        .await
        .map_err(api_error)?
    {
        return Err(unprocessable(format!(
            "{} does not descend from {id}, so its codes have no parent links to roll up through.",
            req.from
        )));
    }
    if fine.spec.vintage != coarse.spec.vintage {
        return Err(unprocessable(format!(
            "The vintages differ: {} is {}, {id} is {}.",
            req.from, fine.spec.vintage, coarse.spec.vintage
        )));
    }

    let d = geo_registry::get(&state.pool, &req.dataset)
        .await
        .map_err(internal)?
        .ok_or_else(ApiError::dataset_not_found)?;
    let granted = geo_registry::is_granted(&state.pool, &req.dataset, &host)
        .await
        .map_err(internal)?;
    if !geo_registry::can_read(&d, &host, granted) {
        return Err(ApiError::dataset_not_found());
    }
    if d.kind == Kind::Projection {
        return Err(unprocessable(
            "Projected data cannot be rolled up yet. Roll up the observed counts instead.",
        ));
    }
    if d.source != geo_registry::Source::Duckdb || d.location.contains("://") {
        return Err(unprocessable(
            "Only file datasets can be rolled up for now.",
        ));
    }
    if !matches!(d.kind, Kind::Vector | Kind::Points | Kind::Table) {
        return Err(unprocessable(format!(
            "Dataset {} cannot be rolled up.",
            req.dataset
        )));
    }
    let geometry_ref = d
        .geometry_ref
        .as_ref()
        .ok_or_else(|| unprocessable("The dataset has no boundary to roll up from."))?;
    let keyed_to = geometry_ref
        .get("boundary")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if keyed_to != req.from {
        return Err(unprocessable(format!(
            "The dataset is keyed to {keyed_to}, not {}.",
            req.from
        )));
    }
    let key = geometry_ref
        .get("join_key")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| unprocessable("The dataset's geometry_ref has no join_key."))?
        .to_string();
    let out_key = coarse.spec.code_field.clone();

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
    if req.columns.is_empty() {
        return Err(unprocessable(
            "Choose at least one numeric column to roll up.",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for c in &req.columns {
        match type_of(c) {
            None => {
                return Err(unprocessable(format!(
                    "Column {c:?} is not a column of the dataset."
                )));
            }
            Some(t) if !is_numeric(&t) => {
                return Err(unprocessable(format!(
                    "Column {c} is not numeric and cannot be rolled up."
                )));
            }
            Some(_) => {}
        }
        if !seen.insert(c.as_str()) {
            return Err(unprocessable(format!("Column {c} is named twice.")));
        }
        if c == &key || c == &out_key {
            return Err(unprocessable(format!(
                "Column {c} is a key column and cannot be rolled up."
            )));
        }
    }

    let links = boundary::parent_links(&state.pool, &req.from, &id)
        .await
        .map_err(api_error)?;
    let rows: Vec<CrosswalkRow> = links
        .into_iter()
        .map(|(from_code, to_code)| CrosswalkRow {
            from_code,
            to_code,
            weight: 1.0,
            overlap: None,
        })
        .collect();

    let new_id = format!("ds_{}", uuid::Uuid::new_v4().simple());
    let spec = ReaggregateSpec {
        key: key.clone(),
        out_key: out_key.clone(),
        columns: req.columns.clone(),
        method: Method::Sum,
    };
    let out = write_derived(&state, &d, rows, spec, &format!("{new_id}.parquet")).await?;
    if out.unmatched > 0 {
        let _ = std::fs::remove_file(&out.path);
        return Err(unprocessable(format!(
            "{} source rows have no parent link to {id}, so the roll-up would be short. Nothing was registered.",
            out.unmatched
        )));
    }

    let mut out_columns = vec![json!({"name": out_key, "type": "varchar"})];
    out_columns.extend(
        req.columns
            .iter()
            .map(|c| json!({"name": c, "type": "double"})),
    );
    let expires_at = rfc3339_in_days(state.config.query_derived_ttl_days);
    let new = geo_registry::NewDataset {
        id: new_id.clone(),
        kind: Kind::Table,
        source: geo_registry::Source::Duckdb,
        name: format!("{} rolled up to {}", d.name, id),
        location: out.path.to_string_lossy().to_string(),
        geometry_ref: Some(json!({"boundary": id, "join_key": out_key})),
        tiles_path: None,
        crs_source: None,
        schema: json!({"columns": out_columns}),
        provenance: json!({
            "derived_from": d.id,
            "rollup": "parent_sum",
            "from": req.from,
            "to": id,
            "label": "Rolled up",
            "estimated": false,
        }),
        owner_host: host.clone(),
        expires_at: Some(expires_at.clone()),
        pinned: false,
        managed: true,
        row_count: Some(out.rows),
        extent: None,
        stats: None,
    };
    // `insert` checks the geometry_ref against the coarse boundary. On refusal the file goes and
    // no dataset row is written.
    if let Err(e) = geo_registry::insert(&state.pool, &new).await {
        let _ = std::fs::remove_file(&out.path);
        return Err(api_error(e));
    }
    Ok((
        StatusCode::CREATED,
        Json(RollupResponse {
            dataset_id: new_id,
            row_count: out.rows,
            expires_at,
            label: "Rolled up".into(),
            method: "parent_sum".into(),
            from: req.from,
            to: id,
        }),
    ))
}
