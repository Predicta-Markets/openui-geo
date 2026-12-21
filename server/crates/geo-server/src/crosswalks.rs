//! Crosswalk routes (OUG-31): register a host-supplied weights file between two boundaries, or
//! compute area weights from the two boundaries' geometry.
//!
//! A host sends `multipart/form-data` with the text parts `from`, `to` and `weights` (`population`
//! or `custom`) and a `file` part of `from_code,to_code,weight` rows. Area crosswalks are asked for
//! with `application/json`: `{"from": "...", "to": "...", "weights": "area"}`. No URL is fetched.

use axum::Json;
use axum::extract::{FromRequest, Multipart, Request, State};
use axum::http::{StatusCode, header};
use geo_registry::boundary::{self, Boundary};
use geo_registry::boundary_ingest::WorkDir;
use geo_registry::crosswalk::{self, Crosswalk, NewCrosswalk, WeightRow};
use geo_registry::crosswalk_area;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::app::AppState;
use crate::auth::Host;
use crate::boundaries::{api_error, body_error};
use crate::error::ApiError;

/// Asks for an area crosswalk between two boundaries the host can read.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaRequest {
    /// The source boundary ID.
    pub from: String,
    /// The target boundary ID.
    pub to: String,
    /// Must be `area`: the server computes area weights only. Host weights come as a file.
    pub weights: String,
}

/// The registered crosswalk.
#[derive(Debug, Serialize, ToSchema)]
pub struct CrosswalkResponse {
    pub id: String,
    pub from: String,
    pub to: String,
    /// `area`, `population` or `custom`.
    pub weights: String,
    /// True when the weights came from tiles, so areas are quantised to `zoom`.
    pub approximate: bool,
    pub zoom: Option<i32>,
    /// Number of weight rows stored.
    pub rows: usize,
    pub created_at: String,
}

fn response(cw: &Crosswalk, rows: usize) -> CrosswalkResponse {
    CrosswalkResponse {
        id: cw.id.clone(),
        from: cw.from_boundary.clone(),
        to: cw.to_boundary.clone(),
        weights: cw.weights.clone(),
        approximate: cw.approximate,
        zoom: cw.zoom,
        rows,
        created_at: cw.created_at.clone(),
    }
}

/// A boundary the host can read. Unknown and invisible read the same, so existence is not leaked.
pub(crate) async fn visible_boundary(
    state: &AppState,
    id: &str,
    host: &str,
) -> Result<Boundary, ApiError> {
    let not_visible = || ApiError::not_found_with("no such boundary");
    let b = boundary::get(&state.pool, id)
        .await
        .map_err(api_error)?
        .ok_or_else(not_visible)?;
    let granted = geo_registry::is_granted(&state.pool, id, host)
        .await
        .map_err(api_error)?;
    if geo_registry::can_read(&b.dataset, host, granted) {
        Ok(b)
    } else {
        Err(not_visible())
    }
}

/// The text parts and the file part of a multipart upload.
#[derive(Default)]
struct Form {
    from: Option<String>,
    to: Option<String>,
    weights: Option<String>,
    file: Option<Vec<u8>>,
}

/// Reads the form, holding the file in memory under the boundary size limit.
async fn read_form(req: Request, state: &AppState) -> Result<Form, ApiError> {
    let max = state.config.boundary_max_bytes;
    let mut multipart = Multipart::from_request(req, state)
        .await
        .map_err(|e| body_error(e, max))?;
    let mut form = Form::default();
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| body_error(e, max))?
    {
        let name = field.name().unwrap_or_default().to_string();
        match name.as_str() {
            "file" => {
                if form.file.is_some() {
                    return Err(ApiError::bad_request("send one file part"));
                }
                let mut buf = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(|e| body_error(e, max))? {
                    if buf.len() as u64 + chunk.len() as u64 > max {
                        return Err(ApiError::payload_too_large(format!(
                            "crosswalk file is larger than {max} bytes"
                        )));
                    }
                    buf.extend_from_slice(&chunk);
                }
                form.file = Some(buf);
            }
            "from" | "to" | "weights" => {
                let text = field.text().await.map_err(|e| body_error(e, max))?;
                let text = text.trim().to_string();
                match name.as_str() {
                    "from" => form.from = Some(text),
                    "to" => form.to = Some(text),
                    _ => form.weights = Some(text),
                }
            }
            other => {
                return Err(ApiError::bad_request(format!(
                    "unknown form field {other:?}; send from, to, weights and file"
                )));
            }
        }
    }
    Ok(form)
}

/// Parses `from_code,to_code,weight` rows. The first line must be that header. Codes are the text
/// between the commas (trimmed); quoted CSV fields are not supported.
pub fn parse_weight_csv(bytes: &[u8]) -> Result<Vec<WeightRow>, ApiError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| ApiError::bad_request("the crosswalk file must be UTF-8 text"))?;
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let (_, header) = lines
        .next()
        .ok_or_else(|| ApiError::bad_request("the crosswalk file is empty"))?;
    let cols: Vec<String> = header
        .split(',')
        .map(|c| c.trim().to_ascii_lowercase())
        .collect();
    if cols != ["from_code", "to_code", "weight"] {
        return Err(ApiError::bad_request(
            "the first line of the crosswalk file must be from_code,to_code,weight",
        ));
    }
    let mut out = Vec::new();
    for (n, line) in lines {
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        if parts.len() != 3 || parts[0].is_empty() || parts[1].is_empty() {
            return Err(ApiError::bad_request(format!(
                "line {}: expected from_code,to_code,weight",
                n + 1
            )));
        }
        let weight: f64 = parts[2].parse().map_err(|_| {
            ApiError::bad_request(format!(
                "line {}: weight must be a number, got {:?}",
                n + 1,
                parts[2]
            ))
        })?;
        out.push(WeightRow {
            from_code: parts[0].to_string(),
            to_code: parts[1].to_string(),
            weight,
            overlap: None,
        });
    }
    Ok(out)
}

/// Register a crosswalk between two boundaries. Send `multipart/form-data` with a weights file, or
/// `application/json` with `weights: "area"` to compute area weights from the boundaries.
#[utoipa::path(
    post,
    path = "/v1/crosswalks",
    summary = "Register a crosswalk",
    description = "Send multipart/form-data with from, to, weights (population or custom) and a file part of from_code,to_code,weight rows, or application/json with from, to and weights: area.",
    request_body(content = Object, content_type = "multipart/form-data"),
    security(("bearer" = [])),
    responses(
        (status = 201, description = "The registered crosswalk", body = CrosswalkResponse),
        (status = 400, description = "Invalid weights, codes, file or boundary size", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such boundary (not visible to the host)", body = crate::error::ErrorEnvelope),
        (status = 413, description = "The file is larger than the limit", body = crate::error::ErrorEnvelope),
        (status = 503, description = "Storage or GDAL is not available, or timed out", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn register(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    req: Request,
) -> Result<(StatusCode, Json<CrosswalkResponse>), ApiError> {
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let (from, to, weights, rows, approximate, zoom) = if content_type
        .starts_with("multipart/form-data")
    {
        let form = read_form(req, &state).await?;
        let from = form
            .from
            .ok_or_else(|| ApiError::bad_request("give a from boundary"))?;
        let to = form
            .to
            .ok_or_else(|| ApiError::bad_request("give a to boundary"))?;
        let weights = form
            .weights
            .ok_or_else(|| ApiError::bad_request("give weights: population or custom"))?;
        crosswalk::validate_weights(&weights).map_err(api_error)?;
        if weights == "area" {
            return Err(ApiError::bad_request(
                "area crosswalks are asked for as JSON: {\"from\", \"to\", \"weights\": \"area\"}",
            ));
        }
        let file = form
            .file
            .ok_or_else(|| ApiError::bad_request("give a file part named file"))?;
        let rows = parse_weight_csv(&file)?;
        (from, to, weights, rows, false, None)
    } else if content_type.starts_with("application/json") {
        let Json(body) = Json::<AreaRequest>::from_request(req, &state)
            .await
            .map_err(|e| {
                if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    ApiError::payload_too_large("the request body is too large")
                } else {
                    ApiError::bad_request(e.body_text())
                }
            })?;
        if body.weights != "area" {
            return Err(ApiError::bad_request(
                "JSON crosswalks compute area weights: send weights \"area\"; send population or custom weights as a multipart file",
            ));
        }
        let area = area_weights(&state, &host, &body.from, &body.to).await?;
        (
            body.from,
            body.to,
            "area".to_string(),
            area.rows,
            true,
            Some(area.zoom),
        )
    } else {
        return Err(ApiError::bad_request(
            "send application/json for an area crosswalk, or multipart/form-data with a file",
        ));
    };
    visible_boundary(&state, &from, &host).await?;
    visible_boundary(&state, &to, &host).await?;
    let nc = NewCrosswalk {
        id: crosswalk::new_id(),
        owner_host: host,
        from_boundary: from,
        to_boundary: to,
        weights,
        approximate,
        zoom,
        rows,
    };
    let count = nc.rows.len();
    let cw = crosswalk::insert(&state.pool, &nc)
        .await
        .map_err(api_error)?;
    Ok((StatusCode::CREATED, Json(response(&cw, count))))
}

/// Area weights for a pair the host can read. The tiles are downloaded into a work directory that
/// is removed on every path, when the guard drops.
pub(crate) async fn area_weights(
    state: &AppState,
    host: &str,
    from: &str,
    to: &str,
) -> Result<crosswalk_area::Area, ApiError> {
    let from_b = visible_boundary(state, from, host).await?;
    let to_b = visible_boundary(state, to, host).await?;
    let work = WorkDir::create(&state.config.scratch_dir).map_err(api_error)?;
    let from_tiles = crosswalk_area::fetch_tiles(
        state.store.as_ref(),
        &from_b.dataset.location,
        &work.path().join("from.pmtiles"),
    )
    .await
    .map_err(api_error)?;
    let to_tiles = crosswalk_area::fetch_tiles(
        state.store.as_ref(),
        &to_b.dataset.location,
        &work.path().join("to.pmtiles"),
    )
    .await
    .map_err(api_error)?;
    let cfg = state.config.register_config().ingest;
    let area = crosswalk_area::build(
        &state.pool,
        &cfg,
        crosswalk_area::Side {
            boundary: &from_b,
            tiles: &from_tiles,
        },
        crosswalk_area::Side {
            boundary: &to_b,
            tiles: &to_tiles,
        },
    )
    .await
    .map_err(api_error)?;
    drop(work);
    Ok(area)
}
