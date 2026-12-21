//! Raster tiles: the public query contract and the mapping to the TiTiler sidecar.
//!
//! The client sends only `colormap`, `rescale` and `expression`. Each value is checked here, and
//! only the checked values reach the sidecar, under fixed names in a fixed order. The sidecar's
//! own `colormap` parameter takes JSON for custom colormaps, so a client value is never sent under
//! that name: a named colormap goes out as `colormap_name`.

use std::sync::OnceLock;
use std::time::Duration;

use axum::Extension;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use geo_registry::boundary_register::zones_location;
use geo_registry::{Dataset, Kind, MANAGED_PREFIX, NewDataset, Source};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::access;
use crate::app::AppState;
use crate::auth::Host;
use crate::error::ApiError;
use crate::ingest::WorkDir;
use crate::ingest::gdal;
use crate::query::rfc3339_in_days;

/// Named colormaps a client may ask for. `openui` is the placeholder palette.
pub const PUBLIC_COLORMAPS: &[&str] = &["blues", "viridis", "rdbu", "openui"];
pub const MAX_EXPRESSION_LEN: usize = 200;
pub const MAX_ZOOM: u32 = 24;
/// The only tile matrix set the sidecar is asked for.
pub const TILE_MATRIX_SET: &str = "WebMercatorQuad";
const MAX_NUMBER_LEN: usize = 32;

/// Public parameters a tile or TileJSON request may carry, after validation.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RasterParams {
    pub colormap: Option<&'static str>,
    /// Canonical `min,max`, rebuilt from the parsed numbers.
    pub rescale: Option<String>,
    pub expression: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub z: u32,
    pub x: u32,
    pub y: u32,
}

fn bad(message: &str) -> ApiError {
    ApiError::bad_request(message)
}

/// Accept the public keys only, each at most once. Any other key (`url`, `format`, ...) is 400.
pub fn validate_params(pairs: &[(String, String)]) -> Result<RasterParams, ApiError> {
    let mut seen: Vec<&str> = Vec::new();
    for (key, _) in pairs {
        if !matches!(key.as_str(), "colormap" | "rescale" | "expression") {
            return Err(bad("Unknown query parameter."));
        }
        if seen.contains(&key.as_str()) {
            return Err(bad("Each query parameter may be given only once."));
        }
        seen.push(key);
    }

    let mut params = RasterParams::default();
    for (key, value) in pairs {
        match key.as_str() {
            "colormap" => params.colormap = Some(validate_colormap(value)?),
            "rescale" => params.rescale = Some(validate_rescale(value)?),
            "expression" => {
                validate_expression(value)?;
                params.expression = Some(value.clone());
            }
            _ => unreachable!("keys were checked above"),
        }
    }
    Ok(params)
}

pub fn validate_colormap(value: &str) -> Result<&'static str, ApiError> {
    PUBLIC_COLORMAPS
        .iter()
        .copied()
        .find(|name| *name == value)
        .ok_or_else(|| bad("Colormap is not one of the allowed names."))
}

fn is_plain_number(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_NUMBER_LEN
        && s.bytes()
            .all(|b| b.is_ascii_digit() || b == b'.' || b == b'-')
}

/// `min,max` with two finite numbers and min below max.
pub fn validate_rescale(value: &str) -> Result<String, ApiError> {
    let parts: Vec<&str> = value.split(',').collect();
    let [low, high] = parts.as_slice() else {
        return Err(bad("Rescale must be two numbers, min,max."));
    };
    if !is_plain_number(low) || !is_plain_number(high) {
        return Err(bad("Rescale must be two numbers, min,max."));
    }
    let (Ok(low), Ok(high)) = (low.parse::<f64>(), high.parse::<f64>()) else {
        return Err(bad("Rescale must be two numbers, min,max."));
    };
    if !low.is_finite() || !high.is_finite() || low >= high {
        return Err(bad("Rescale minimum must be below the maximum."));
    }
    Ok(format!("{low},{high}"))
}

/// Band references (`b1`), numbers, `+ - * /`, parentheses and spaces. Doubled `*` or `/` mean
/// power or floor division in the evaluator, so they are refused too. The sidecar runs the same
/// rules again.
pub fn validate_expression(value: &str) -> Result<(), ApiError> {
    if value.len() > MAX_EXPRESSION_LEN {
        return Err(bad("Expression is too long."));
    }
    let bytes = value.as_bytes();
    let mut i = 0;
    let mut tokens = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'b' {
            let start = i + 1;
            let end = digits_end(bytes, start);
            if end == start {
                return Err(bad("Expression contains a token that is not allowed."));
            }
            i = end;
        } else if c.is_ascii_digit() {
            let mut end = digits_end(bytes, i);
            if end < bytes.len() && bytes[end] == b'.' {
                let frac_end = digits_end(bytes, end + 1);
                if frac_end == end + 1 {
                    return Err(bad("Expression contains a token that is not allowed."));
                }
                end = frac_end;
            }
            i = end;
        } else if matches!(c, b'+' | b'-' | b'*' | b'/' | b'(' | b')') {
            i += 1;
        } else {
            return Err(bad("Expression contains a token that is not allowed."));
        }
        tokens += 1;
    }
    if tokens == 0 {
        return Err(bad("Expression is empty."));
    }
    let compact: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.contains("**") || compact.contains("//") {
        return Err(bad("Expression contains a token that is not allowed."));
    }
    Ok(())
}

fn digits_end(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    i
}

/// Integers only, with z in 0..=24 and x and y inside the tile matrix at that zoom.
pub fn validate_tile(z: &str, x: &str, y: &str) -> Result<Tile, ApiError> {
    let z = whole(z).filter(|z| *z <= MAX_ZOOM).ok_or_else(tile_error)?;
    let side = 1u64 << z;
    let x = whole(x)
        .filter(|x| u64::from(*x) < side)
        .ok_or_else(tile_error)?;
    let y = whole(y)
        .filter(|y| u64::from(*y) < side)
        .ok_or_else(tile_error)?;
    Ok(Tile { z, x, y })
}

fn tile_error() -> ApiError {
    bad("Tile coordinates must be whole numbers inside the zoom range.")
}

fn whole(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 10 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok()
}

/// The query sent to the sidecar. `url` is the dataset's stored location, read from the registry
/// record; the client never supplies it. Keys come in this fixed order and nothing else is added.
pub fn sidecar_query(location: &str, params: &RasterParams) -> Vec<(&'static str, String)> {
    let mut query = vec![("url", location.to_string())];
    if let Some(name) = params.colormap {
        query.push(("colormap_name", name.to_string()));
    }
    if let Some(rescale) = &params.rescale {
        query.push(("rescale", rescale.clone()));
    }
    if let Some(expression) = &params.expression {
        query.push(("expression", expression.clone()));
    }
    query
}

// ---- Proxy handlers -------------------------------------------------------------------------

/// TileJSON keys kept from the sidecar. Everything else is dropped, so nothing names the sidecar
/// or the dataset's storage location.
const TILEJSON_KEYS: &[&str] = &["tilejson", "bounds", "minzoom", "maxzoom", "center"];

static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

/// One client for every sidecar call. Redirects are not followed.
fn client() -> &'static reqwest::Client {
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("client settings are constant and valid")
    })
}

fn query_pairs(raw: Option<String>) -> Vec<(String, String)> {
    raw.map(|q| {
        form_urlencoded::parse(q.as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    })
    .unwrap_or_default()
}

fn sidecar_url(base: &str, path: &str, query: &[(&'static str, String)]) -> String {
    let mut ser = form_urlencoded::Serializer::new(String::new());
    for (key, value) in query {
        ser.append_pair(key, value);
    }
    format!("{}{}?{}", base.trim_end_matches('/'), path, ser.finish())
}

/// Connect failure or timeout is 503; any other failure is a bad answer, 502. The error text is
/// never passed on: reqwest puts the URL, with the storage location, into its messages.
fn transport_error(err: reqwest::Error) -> ApiError {
    if err.is_connect() || err.is_timeout() {
        tracing::warn!("tile service unreachable");
        ApiError::unavailable_with("The tile service is not reachable.")
    } else {
        tracing::warn!("tile service sent an unreadable answer");
        ApiError::upstream_error()
    }
}

/// Before the sidecar reads an http(s) source, its host must resolve to a public address, or be
/// listed in `GEO_ALLOW_PRIVATE_SOURCES`. The check runs on every request. The sidecar is not
/// pinned because it never reads http(s): it refuses those sources, so GDAL only ever gets local
/// paths and `s3://` URLs (`docs/security.md`). The refusal names no location: the stored URL stays
/// out of client errors (see `transport_error`).
async fn check_source(state: &AppState, location: &str) -> Result<(), ApiError> {
    let Ok(url) = reqwest::Url::parse(location) else {
        return Ok(());
    };
    if !matches!(url.scheme(), "http" | "https") {
        return Ok(());
    }
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else {
        return Err(ApiError::unprocessable(
            "source_unreadable",
            "The raster source has no usable host.",
        ));
    };
    geo_net::resolve_checked(host, Some(port), &state.config.allow_private_sources)
        .await
        .map(|_| ())
        .map_err(|e| match e {
            geo_net::Refusal::Private(_) => ApiError::unprocessable(
                "source_private_address",
                "The raster source resolves to a private, loopback, link-local or metadata address, which is not allowed.",
            ),
            geo_net::Refusal::Unresolved => {
                ApiError::unavailable_with("The raster source host could not be resolved.")
            }
        })
}

/// GET the sidecar. Any answer other than 2xx (redirects included) is 502 and its body is dropped.
async fn sidecar_get(url: &str) -> Result<(Option<String>, Vec<u8>), ApiError> {
    let res = client().get(url).send().await.map_err(transport_error)?;
    let status = res.status();
    if !status.is_success() {
        tracing::warn!(status = status.as_u16(), "tile service returned an error");
        return Err(ApiError::upstream_error());
    }
    let content_type = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let bytes = res.bytes().await.map_err(|_| ApiError::upstream_error())?;
    Ok((content_type, bytes.to_vec()))
}

/// Whether the sidecar answers its health route. Reported as `up` or `down` only.
pub async fn sidecar_status(base: &str) -> &'static str {
    let url = format!("{}/healthz", base.trim_end_matches('/'));
    match client()
        .get(url)
        .timeout(Duration::from_secs(2))
        .send()
        .await
    {
        Ok(res) if res.status().is_success() => "up",
        _ => "down",
    }
}

/// `GET /v1/tiles/{id}/{z}/{x}/{y}` for a raster dataset: one PNG tile from the sidecar. The
/// caller (`tiles::tile`) has already checked access and the kind.
pub(crate) async fn tile(
    state: &AppState,
    dataset: &Dataset,
    (z, x, y): (&str, &str, &str),
    raw: Option<String>,
) -> Result<Response, ApiError> {
    let params = validate_params(&query_pairs(raw))?;
    let t = validate_tile(z, x, y)?;
    let base = state
        .config
        .raster_url
        .as_deref()
        .ok_or_else(|| ApiError::unavailable_with("GEO_RASTER_URL is not set."))?;
    let path = format!("/cog/tiles/{TILE_MATRIX_SET}/{}/{}/{}", t.z, t.x, t.y);
    check_source(state, &dataset.location).await?;
    let url = sidecar_url(base, &path, &sidecar_query(&dataset.location, &params));
    let (content_type, bytes) = sidecar_get(&url).await?;
    let content_type = content_type.unwrap_or_else(|| "application/octet-stream".to_string());
    Ok(([(header::CONTENT_TYPE, content_type)], bytes).into_response())
}

/// `GET /v1/tiles/{id}.json` for a raster dataset: TileJSON whose `tiles` template points at
/// geo-server. The caller (`tiles::tilejson`) has already checked access and the kind.
pub(crate) async fn tilejson(
    state: &AppState,
    dataset: &Dataset,
    raw: Option<String>,
) -> Result<Response, ApiError> {
    let params = validate_params(&query_pairs(raw))?;
    let public = state.config.public_url.as_deref().ok_or_else(|| {
        ApiError::unavailable_with("GEO_PUBLIC_URL is not set, so TileJSON cannot be built.")
    })?;
    let base = state
        .config
        .raster_url
        .as_deref()
        .ok_or_else(|| ApiError::unavailable_with("GEO_RASTER_URL is not set."))?;
    check_source(state, &dataset.location).await?;
    let url = sidecar_url(
        base,
        &format!("/cog/{TILE_MATRIX_SET}/tilejson.json"),
        &sidecar_query(&dataset.location, &params),
    );
    let (_, bytes) = sidecar_get(&url).await?;
    let upstream: Value = serde_json::from_slice(&bytes).map_err(|_| ApiError::upstream_error())?;
    let Value::Object(upstream) = upstream else {
        return Err(ApiError::upstream_error());
    };

    let mut out = Map::new();
    for key in TILEJSON_KEYS {
        if let Some(value) = upstream.get(*key) {
            out.insert((*key).to_string(), value.clone());
        }
    }
    out.insert(
        "tiles".to_string(),
        json!([tiles_template(public, &dataset.id, &params)]),
    );
    Ok(Json(Value::Object(out)).into_response())
}

/// The client-facing template. Only validated public parameters appear in the query.
fn tiles_template(public: &str, id: &str, params: &RasterParams) -> String {
    let mut ser = form_urlencoded::Serializer::new(String::new());
    if let Some(name) = params.colormap {
        ser.append_pair("colormap", name);
    }
    if let Some(rescale) = &params.rescale {
        ser.append_pair("rescale", rescale);
    }
    if let Some(expression) = &params.expression {
        ser.append_pair("expression", expression);
    }
    let qs = ser.finish();
    let query = if qs.is_empty() {
        String::new()
    } else {
        format!("?{qs}")
    };
    format!(
        "{}/v1/tiles/{}/{{z}}/{{x}}/{{y}}{}",
        public.trim_end_matches('/'),
        id,
        query
    )
}

// ---- Zonal statistics -----------------------------------------------------------------------

/// The statistics the sidecar computes, as clients name them.
pub const STAT_NAMES: &[&str] = &["mean", "min", "max", "sum", "count", "p10", "p90"];
/// Largest band number a client may ask for (GeoTIFF band counts are far below this).
const MAX_STATS_BAND: u32 = 64;
/// The sidecar returns the result's summary in this header, as JSON.
const SUMMARY_HEADER: &str = "x-geo-raster-summary";
/// Seconds geo-server waits past the sidecar's own limit, so the sidecar's answer comes first.
const STATS_GRACE_SECS: u64 = 10;
/// Zone fields a vector layer is keyed by when the client names none.
const DEFAULT_ZONE_FIELDS: &[&str] = &["code", "pcode", "id"];
const NO_POLYGON_FILE: &str = "This layer has no polygon file. Upload it as GeoParquet.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatsBody {
    zones: String,
    stats: Vec<String>,
    #[serde(default)]
    band: Option<u32>,
    #[serde(default)]
    zone_field: Option<String>,
}

/// A checked statistics request. The zones are still a client's dataset ID at this point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsRequest {
    pub zones: String,
    pub stats: Vec<String>,
    pub band: u32,
    pub zone_field: Option<String>,
}

/// Parses and checks the JSON body: the zones ID, the statistics (each once), the band and an
/// optional zone field. The sidecar checks the same rules again.
pub fn validate_stats_body(bytes: &[u8]) -> Result<StatsRequest, ApiError> {
    let body: StatsBody = serde_json::from_slice(bytes)
        .map_err(|_| bad("Body must be JSON with zones and stats."))?;
    check_stats(body.zones, body.stats, body.band, body.zone_field)
}

/// The same checks for the HTTP body and for the `raster_stats` tool's arguments.
pub fn check_stats(
    zones: String,
    stats: Vec<String>,
    band: Option<u32>,
    zone_field: Option<String>,
) -> Result<StatsRequest, ApiError> {
    if zones.trim().is_empty() {
        return Err(bad("zones is required."));
    }
    if stats.is_empty() {
        return Err(bad("stats must list one or more statistics."));
    }
    if stats.iter().any(|s| !STAT_NAMES.contains(&s.as_str())) {
        return Err(bad(&format!(
            "stats may only contain: {}.",
            STAT_NAMES.join(", ")
        )));
    }
    let mut seen: Vec<&str> = Vec::new();
    for stat in &stats {
        if seen.contains(&stat.as_str()) {
            return Err(bad("stats may name each statistic once."));
        }
        seen.push(stat);
    }
    let band = band.unwrap_or(1);
    if !(1..=MAX_STATS_BAND).contains(&band) {
        return Err(bad("band must be a band number from 1."));
    }
    if let Some(field) = &zone_field
        && (field.trim().is_empty() || stats.contains(field) || field == "geometry")
    {
        return Err(bad(
            "zone_field must name a column that is not a statistic or the geometry.",
        ));
    }
    Ok(StatsRequest {
        zones,
        stats,
        band,
        zone_field,
    })
}

/// What a statistics run registered: the result's ID, name, row count and column names. No
/// geometry and no rows.
#[derive(Debug, Clone)]
pub struct StatsResult {
    pub id: String,
    pub name: String,
    pub row_count: i64,
    pub columns: Vec<String>,
    pub zone_field: String,
    pub statistics: Vec<String>,
}

/// The zones a run covers, checked against the registry.
#[derive(Debug, Clone)]
struct Zones {
    id: String,
    name: String,
    /// `s3://` GeoParquet the sidecar reads: a boundary's zone file, or the vector dataset's file.
    location: String,
    zone_field: String,
    zone_type: String,
    /// Set for a boundary, so the result joins to it on its code field.
    geometry_ref: Option<Value>,
    row_count: Option<i64>,
    extent: Option<Vec<f64>>,
    boundary: bool,
}

/// The first string column named like a zone code, in the layer's column order.
fn default_zone_field(schema: &Value) -> Option<(String, String)> {
    columns(schema)
        .into_iter()
        .find(|(name, ty)| DEFAULT_ZONE_FIELDS.contains(&name.as_str()) && is_text_type(ty))
}

fn columns(schema: &Value) -> Vec<(String, String)> {
    schema
        .get("columns")
        .and_then(Value::as_array)
        .map(|cols| {
            cols.iter()
                .filter_map(|c| {
                    let name = c.get("name")?.as_str()?.to_string();
                    let ty = c
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    Some((name, ty))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn is_text_type(ty: &str) -> bool {
    let ty = ty.to_ascii_lowercase();
    ty.contains("char") || ty.contains("text") || ty.contains("string")
}

async fn resolve_zones(
    state: &AppState,
    host: &str,
    id: &str,
    requested: Option<&str>,
) -> Result<Zones, ApiError> {
    let d = access::readable(state, id, host).await?;
    if d.kind == Kind::Boundary {
        let b = geo_registry::boundary::get(&state.pool, id)
            .await
            .map_err(access::internal)?
            .ok_or_else(ApiError::dataset_not_found)?;
        let code = b.spec.code_field.clone();
        if requested.is_some_and(|f| f != code) {
            return Err(bad(&format!(
                "zone_field must be the boundary's code field, {code}."
            )));
        }
        let location = zones_location(&d.location).ok_or_else(|| bad(NO_POLYGON_FILE))?;
        return Ok(Zones {
            id: d.id.clone(),
            name: d.name.clone(),
            location,
            zone_field: code.clone(),
            zone_type: "text".into(),
            geometry_ref: Some(json!({"boundary": d.id, "join_key": code})),
            row_count: d.row_count,
            extent: d.extent.clone(),
            boundary: true,
        });
    }
    let vector = matches!(d.kind, Kind::Vector | Kind::Points | Kind::Table);
    if !(vector && d.source == Source::Duckdb && d.location.ends_with("parquet")) {
        return Err(bad(NO_POLYGON_FILE));
    }
    let cols = columns(&d.schema);
    let (zone_field, zone_type) = match requested {
        Some(field) => {
            if !cols.is_empty() && !cols.iter().any(|(n, _)| n == field) {
                return Err(bad("zone_field is not a column of this layer."));
            }
            let ty = cols
                .iter()
                .find(|(n, _)| n == field)
                .map_or_else(|| "text".to_string(), |(_, t)| t.clone());
            (field.to_string(), ty)
        }
        None => default_zone_field(&d.schema)
            .ok_or_else(|| bad("Name zone_field: this layer has no code, pcode or id column."))?,
    };
    Ok(Zones {
        id: d.id.clone(),
        name: d.name.clone(),
        location: d.location.clone(),
        zone_field,
        zone_type,
        geometry_ref: None,
        row_count: d.row_count,
        extent: d.extent.clone(),
        boundary: false,
    })
}

/// What the sidecar reports beside the GeoParquet it returns.
#[derive(Debug, Deserialize)]
struct SidecarSummary {
    zone_count: i64,
    columns: Vec<String>,
}

/// The sidecar's answer to a statistics run: the GeoParquet bytes and its summary.
async fn sidecar_stats(
    base: &str,
    body: &Value,
    timeout: Duration,
    boundary: bool,
) -> Result<(Vec<u8>, SidecarSummary), ApiError> {
    let url = format!("{}/stats", base.trim_end_matches('/'));
    // Per request: the shared client keeps its 20 s limit for tiles.
    let res = client()
        .post(url)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .timeout(timeout)
        .send()
        .await
        .map_err(stats_transport_error)?;
    let status = res.status();
    let summary = res
        .headers()
        .get(SUMMARY_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if !status.is_success() {
        tracing::warn!(
            status = status.as_u16(),
            "statistics service returned an error"
        );
        // Only the sidecar's `detail` is read, and only to pick one of our messages.
        let detail = res
            .bytes()
            .await
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v.get("detail").and_then(Value::as_str).map(str::to_string));
        return Err(stats_status_error(status, boundary, detail.as_deref()));
    }
    let bytes = res
        .bytes()
        .await
        .map_err(|_| ApiError::upstream_error())?
        .to_vec();
    let summary: SidecarSummary = summary
        .and_then(|s| serde_json::from_str::<SidecarSummary>(&s).ok())
        .ok_or_else(ApiError::upstream_error)?;
    Ok((bytes, summary))
}

fn stats_transport_error(err: reqwest::Error) -> ApiError {
    if err.is_timeout() {
        tracing::warn!("statistics service did not answer in time");
        ApiError::new(
            StatusCode::GATEWAY_TIMEOUT,
            "timeout",
            "The statistics run took too long and was stopped.",
        )
    } else {
        transport_error(err)
    }
}

/// Sidecar `detail` texts that mean the zones file is missing or unreadable.
const SIDECAR_ZONES_UNREADABLE: &str = "Zones file cannot be read.";
/// Sidecar `detail` texts that mean it is not set up to read stored zones.
const SIDECAR_ZONES_NOT_CONFIGURED: &[&str] = &[
    "S3 zones are not configured on this sidecar.",
    "Source is not under an allowed prefix.",
    "Source must be a local path or an allowed s3:// URL.",
];

/// The sidecar's answers for a statistics run. Its message is replaced by ours, so no sidecar
/// path or URL reaches the client: its `detail` is only compared with known fixed texts.
fn stats_status_error(status: StatusCode, boundary: bool, detail: Option<&str>) -> ApiError {
    match status.as_u16() {
        413 => ApiError::payload_too_large("The zones or the raster are too large for statistics."),
        400 if detail.is_some_and(|d| SIDECAR_ZONES_NOT_CONFIGURED.contains(&d)) => {
            tracing::warn!(
                detail,
                "statistics service cannot read the source: check its allowed prefixes and S3 settings"
            );
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                "upstream_error",
                "The statistics service is not set up to read these sources. Its allowed prefixes or storage settings need checking.",
            )
        }
        400 if boundary && detail == Some(SIDECAR_ZONES_UNREADABLE) => bad(
            "The boundary's zone file cannot be read. A boundary registered before zone statistics existed has none: register it again.",
        ),
        400 => bad(
            "The raster or the zones cannot be used for statistics. Check the band and the zone field; both must be in EPSG:4326.",
        ),
        504 => ApiError::new(
            StatusCode::GATEWAY_TIMEOUT,
            "timeout",
            "The statistics run took too long and was stopped.",
        ),
        _ => ApiError::upstream_error(),
    }
}

/// The schema the result table records: the zone code, one column per statistic, the geometry.
fn result_schema(zone_field: &str, zone_type: &str, stats: &[String]) -> Value {
    let mut cols = vec![json!({"name": zone_field, "type": zone_type})];
    for stat in stats {
        let ty = if stat == "count" {
            "bigint"
        } else {
            "double precision"
        };
        cols.push(json!({"name": stat, "type": ty}));
    }
    cols.push(json!({"name": "geometry", "type": "geometry"}));
    json!({ "columns": cols })
}

/// `POST /v1/raster/{id}/stats`: per-zone statistics of one raster band, registered as a table
/// keyed by the zones' code field. The caller has already checked access and the kind.
#[utoipa::path(
    post,
    path = "/v1/raster/{id}/stats",
    summary = "Zonal statistics of a raster over zones",
    description = "Computes the chosen statistics of one band per zone (a boundary, or a vector layer stored as GeoParquet) and registers the result as a table dataset keyed by the zones' code field. Limits: the zone count (GEO_RASTER_STATS_MAX_ZONES) and the run time (GEO_RASTER_STATS_TIMEOUT_SECS). Raster and zones must both be in EPSG:4326.",
    params(("id" = String, Path, description = "Raster dataset ID")),
    request_body(content = Object, description = "{\"zones\": \"<boundary or vector dataset id>\", \"stats\": [\"mean\", ...], \"band\": 1, \"zone_field\": \"<vector layers only>\"}"),
    security(("bearer" = [])),
    responses(
        (status = 201, description = "The result table: { id, summary }", body = Object),
        (status = 400, description = "Bad request, or the zones or raster cannot be used", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "A dataset is not visible to this host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset", body = crate::error::ErrorEnvelope),
        (status = 413, description = "Too many zones, or the raster is too large", body = crate::error::ErrorEnvelope),
        (status = 502, description = "The statistics service failed", body = crate::error::ErrorEnvelope),
        (status = 503, description = "The statistics service is not reachable or not configured", body = crate::error::ErrorEnvelope),
        (status = 504, description = "The run took longer than the limit", body = crate::error::ErrorEnvelope),
    )
)]
pub(crate) async fn stats(
    State(state): State<AppState>,
    Extension(Host(host)): Extension<Host>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let req = validate_stats_body(&body)?;
    let result = run_stats(&state, &host, &id, req).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": result.id,
            "summary": {
                "name": result.name,
                "row_count": result.row_count,
                "zone_field": result.zone_field,
                "columns": result.columns,
                "statistics": result.statistics,
            },
        })),
    )
        .into_response())
}

/// Runs a checked statistics request for `host` on raster dataset `id`, and registers the result.
/// The HTTP route and the `raster_stats` tool both call this.
pub async fn run_stats(
    state: &AppState,
    host: &str,
    id: &str,
    req: StatsRequest,
) -> Result<StatsResult, ApiError> {
    let raster = access::readable(state, id, host).await?;
    if raster.kind != Kind::Raster {
        return Err(bad("Only raster datasets have statistics."));
    }
    let zones = resolve_zones(state, host, &req.zones, req.zone_field.as_deref()).await?;
    let max_zones = state.config.raster_stats_max_zones;
    if zones.row_count.is_some_and(|n| n > max_zones as i64) {
        return Err(ApiError::payload_too_large(format!(
            "The zones have more than {max_zones} areas."
        )));
    }
    // The sidecar reads both locations, so both get the same address check as tiles (OUG-19).
    check_source(state, &raster.location).await?;
    check_source(state, &zones.location).await?;
    let base = state
        .config
        .raster_url
        .as_deref()
        .ok_or_else(|| ApiError::unavailable_with("GEO_RASTER_URL is not set."))?;
    let sidecar_body = json!({
        "raster": raster.location,
        "zones": zones.location,
        "zone_field": zones.zone_field,
        "stats": req.stats,
        "band": req.band,
    });
    let timeout = Duration::from_secs(state.config.raster_stats_timeout_secs + STATS_GRACE_SECS);
    let (bytes, sidecar) = sidecar_stats(base, &sidecar_body, timeout, zones.boundary).await?;

    let work = WorkDir::new().await?;
    let stats_file = work.path().join("stats.parquet");
    tokio::fs::write(&stats_file, &bytes).await.map_err(|e| {
        tracing::error!(error = %e, "cannot write the statistics file");
        ApiError::internal()
    })?;
    let tiles_file = work.path().join("stats.pmtiles");
    gdal::to_pmtiles(
        &stats_file,
        &tiles_file,
        Duration::from_secs(state.config.gdal_timeout_secs),
    )
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "cannot build tiles for the statistics");
        ApiError::internal()
    })?;

    let new_id = format!(
        "{}{}",
        Kind::Table.id_prefix(),
        uuid::Uuid::new_v4().simple()
    );
    let mut written: Vec<String> = Vec::new();
    let location = match state
        .store
        .put_file(
            &format!("{MANAGED_PREFIX}{new_id}/stats.parquet"),
            &stats_file,
        )
        .await
    {
        Ok(loc) => {
            written.push(loc.clone());
            loc
        }
        Err(e) => {
            tracing::error!(error = %e, "could not store the statistics");
            return Err(ApiError::internal());
        }
    };
    let tiles = match state
        .store
        .put_file(
            &format!("{MANAGED_PREFIX}{new_id}/tiles.pmtiles"),
            &tiles_file,
        )
        .await
    {
        Ok(loc) => {
            written.push(loc.clone());
            loc
        }
        Err(e) => {
            tracing::error!(error = %e, "could not store the statistics tiles");
            let _ = state.store.remove_locations(&written).await;
            return Err(ApiError::internal());
        }
    };
    let names: Vec<String> = sidecar
        .columns
        .iter()
        .filter(|c| c.as_str() != "geometry")
        .cloned()
        .collect();
    let name = format!("{} by {}", raster.name, zones.name);
    let new = NewDataset {
        id: new_id.clone(),
        kind: Kind::Table,
        source: Source::Duckdb,
        name: name.clone(),
        location,
        tiles_path: Some(tiles),
        geometry_ref: zones.geometry_ref.clone(),
        crs_source: Some("EPSG:4326".into()),
        schema: result_schema(&zones.zone_field, &zones.zone_type, &req.stats),
        provenance: json!({
            "raster_stats": {
                "raster": raster.id,
                "zones": zones.id,
                "band": req.band,
                "statistics": req.stats,
                "zone_field": zones.zone_field,
            },
            "managed": true,
        }),
        owner_host: host.to_string(),
        expires_at: Some(rfc3339_in_days(state.config.query_derived_ttl_days)),
        pinned: false,
        managed: true,
        row_count: Some(sidecar.zone_count),
        extent: zones.extent.clone(),
        stats: None,
    };
    if let Err(e) = geo_registry::insert(&state.pool, &new).await {
        let _ = state.store.remove_locations(&written).await;
        return Err(crate::boundaries::api_error(e));
    }
    Ok(StatsResult {
        id: new_id,
        name,
        row_count: sidecar.zone_count,
        columns: names,
        zone_field: zones.zone_field,
        statistics: req.stats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn code(err: ApiError) -> &'static str {
        err.code
    }

    #[test]
    fn valid_colormap_and_rescale_are_accepted() {
        let p = validate_params(&pairs(&[("colormap", "blues"), ("rescale", "0,100")])).unwrap();
        assert_eq!(p.colormap, Some("blues"));
        assert_eq!(p.rescale.as_deref(), Some("0,100"));
        assert_eq!(p.expression, None);
    }

    #[test]
    fn empty_query_is_valid() {
        assert_eq!(validate_params(&[]).unwrap(), RasterParams::default());
    }

    #[test]
    fn url_and_unknown_keys_are_rejected() {
        let err = validate_params(&pairs(&[("url", "http://evil/x.tif")])).unwrap_err();
        assert_eq!(code(err), "bad_request");
        let err = validate_params(&pairs(&[("format", "jpg")])).unwrap_err();
        assert_eq!(code(err), "bad_request");
        let err = validate_params(&pairs(&[("colormap", "blues"), ("nodata", "0")])).unwrap_err();
        assert_eq!(code(err), "bad_request");
    }

    #[test]
    fn duplicate_key_is_rejected() {
        let err =
            validate_params(&pairs(&[("colormap", "blues"), ("colormap", "viridis")])).unwrap_err();
        assert_eq!(code(err), "bad_request");
        let err = validate_params(&pairs(&[("url", "a"), ("url", "a")])).unwrap_err();
        assert_eq!(code(err), "bad_request");
    }

    #[test]
    fn unknown_colormap_is_rejected() {
        for bad_value in ["", "jet", "BLUES", r#"{"0":[0,0,0,255]}"#] {
            let err = validate_colormap(bad_value).unwrap_err();
            assert_eq!(code(err), "bad_request", "{bad_value}");
        }
        assert_eq!(validate_colormap("openui").unwrap(), "openui");
    }

    #[test]
    fn expression_accepts_bands_numbers_and_arithmetic() {
        for good in ["b1", "b1 + 2.5 * (b10 - 3) / 4", "(b1-b2)/(b1+b2)", "2*b1"] {
            validate_expression(good).unwrap_or_else(|_| panic!("{good}"));
        }
    }

    #[test]
    fn expression_rejects_injection_and_other_tokens() {
        for bad_value in [
            "__import__('os')",
            "abs(b1)",
            "b1; b2",
            "b1 ** 2",
            "b1 // 2",
            "1e5",
            "b1 & b2",
            "x1 + 1",
            "b",
            "1..2",
            "1.5.5",
            "b1.5",
            "",
            "   ",
            "\u{e9}",
        ] {
            let err = validate_expression(bad_value).unwrap_err();
            assert_eq!(code(err), "bad_request", "{bad_value:?}");
        }
        let long = "b1 ".repeat(100);
        assert_eq!(code(validate_expression(&long).unwrap_err()), "bad_request");
    }

    #[test]
    fn rescale_rejects_bad_values() {
        for bad_value in [
            "0", "0,0", "100,0", "a,b", "NaN,1", "inf,1", "0,1,2", "1e400,2", "+1,2", "1e5,2", "",
            ",",
        ] {
            assert!(validate_rescale(bad_value).is_err(), "{bad_value}");
        }
        assert_eq!(validate_rescale("-1.5,3.25").unwrap(), "-1.5,3.25");
        assert_eq!(validate_rescale("0,100").unwrap(), "0,100");
    }

    #[test]
    fn tile_coordinates_are_checked_against_the_zoom() {
        assert!(validate_tile("0", "0", "0").is_ok());
        assert!(validate_tile("1", "1", "1").is_ok());
        assert!(validate_tile("24", "16777215", "0").is_ok());
        for (z, x, y) in [
            ("25", "0", "0"),
            ("1", "2", "0"),
            ("1", "0", "2"),
            ("-1", "0", "0"),
            ("+1", "0", "0"),
            ("1", "-1", "0"),
            ("1", "1.5", "0"),
            ("", "0", "0"),
            ("0", "1", "0"),
            ("0", "99999999999", "0"),
        ] {
            let err = validate_tile(z, x, y).unwrap_err();
            assert_eq!(code(err), "bad_request", "{z}/{x}/{y}");
        }
    }

    #[test]
    fn sidecar_query_has_exact_keys_and_values() {
        let params = validate_params(&pairs(&[
            ("rescale", "0,100"),
            ("colormap", "blues"),
            ("expression", "b1*2"),
        ]))
        .unwrap();
        let query = sidecar_query("/data/rainfall_sample.tif", &params);
        assert_eq!(
            query,
            vec![
                ("url", "/data/rainfall_sample.tif".to_string()),
                ("colormap_name", "blues".to_string()),
                ("rescale", "0,100".to_string()),
                ("expression", "b1*2".to_string()),
            ]
        );
    }

    #[test]
    fn sidecar_query_adds_nothing_for_an_empty_request() {
        let query = sidecar_query("/data/x.tif", &RasterParams::default());
        assert_eq!(query, vec![("url", "/data/x.tif".to_string())]);
    }
}
