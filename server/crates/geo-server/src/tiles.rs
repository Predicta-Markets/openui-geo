//! Vector tile routes: TileJSON and gzip MVT for a dataset the host may read.
//! Auth is the bearer token, or a short-lived signed URL (see `sign`); either way the host
//! goes through the registry permission check on every request.

use axum::Extension;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use geo_registry::{Dataset, Source};
use geo_tiles::postgis::{self, PostgisTable};
use geo_tiles::{SourceSettings, TileError, TileSource};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::access::readable;
use crate::app::AppState;
use crate::auth::{Host, Signed};
use crate::error::ApiError;
use crate::sign;

const TILE_CACHE_CONTROL: &str = "private, max-age=3600";

fn settings(state: &AppState) -> SourceSettings {
    let c = &state.config;
    SourceSettings {
        allowed_prefixes: c.allowed_source_prefixes.clone(),
        s3_endpoint: c.s3.endpoint_url.clone(),
        s3_bucket: c.s3.bucket.clone(),
        s3_region: c.s3.region.clone(),
        s3_access_key_id: c.s3.access_key_id.clone(),
        s3_secret_access_key: c.s3.secret_access_key.clone(),
    }
}

/// Where a dataset's tiles come from.
enum Provider {
    Pmtiles(TileSource),
    Postgis(PostgisTable, postgis::TableInfo),
}

impl Provider {
    fn tilejson(&self, d: &Dataset, tiles: &[String]) -> Value {
        match self {
            Provider::Pmtiles(src) => src.tilejson(&d.name, tiles),
            Provider::Postgis(t, info) => {
                let mut tj = json!({
                    "tilejson": "3.0.0",
                    "name": d.name,
                    "scheme": "xyz",
                    "format": "pbf",
                    "tiles": tiles,
                    "minzoom": 0,
                    "maxzoom": 14,
                    "vector_layers": postgis::vector_layers(t, info),
                });
                if let Some(e) = d.extent.as_ref().filter(|e| e.len() == 4) {
                    tj["bounds"] = json!(e);
                }
                tj
            }
        }
    }

    /// Gzip MVT bytes, empty when there is no tile.
    async fn tile(&self, state: &AppState, z: u8, x: u32, y: u32) -> Result<Vec<u8>, TileError> {
        match self {
            Provider::Pmtiles(src) => Ok(src.tile(z, x, y).await?.data),
            Provider::Postgis(t, info) => {
                let raw = postgis::tile(&state.pool, t, info, z, x, y).await?;
                Ok(if raw.is_empty() {
                    raw
                } else {
                    geo_tiles::gzip(&raw)
                })
            }
        }
    }
}

async fn source_for(state: &AppState, d: &Dataset) -> Result<Provider, ApiError> {
    let fail = |e: TileError| {
        match &e {
            TileError::NotAllowed(_) => {
                tracing::warn!(id = %d.id, "tile source location not allowed")
            }
            _ => tracing::error!(id = %d.id, error = %e, "cannot open tile source"),
        }
        ApiError::internal()
    };
    match d.source {
        Source::Pmtiles => state
            .tiles
            .get(&d.id, &d.location, &settings(state))
            .await
            .map(Provider::Pmtiles)
            .map_err(fail),
        Source::Postgis => {
            let t = PostgisTable::parse(&d.location, d.geometry_ref.as_ref()).map_err(fail)?;
            let info = postgis::describe(&state.pool, &t).await.map_err(fail)?;
            Ok(Provider::Postgis(t, info))
        }
        _ => Err(ApiError::no_tiles()),
    }
}

fn base_url(state: &AppState, headers: &HeaderMap) -> Option<String> {
    if let Some(u) = &state.config.public_url {
        return Some(u.clone());
    }
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .filter(|p| matches!(*p, "http" | "https"))
        .unwrap_or("http");
    Some(format!("{proto}://{host}"))
}

/// TileJSON for a vector dataset, with signed tile URLs.
#[utoipa::path(
    get,
    path = "/v1/tiles/{id}",
    summary = "TileJSON",
    params(("id" = String, Path, description = "Dataset ID followed by .json, for example ds_wards.json")),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "TileJSON 3.0 with bounds, zoom range, vector_layers and signed tile URLs", body = Object),
        (status = 401, description = "Missing or invalid token or signature", body = crate::error::ErrorEnvelope),
        (status = 403, description = "Dataset belongs to another host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset, or it has no vector tiles", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn tilejson(
    State(state): State<AppState>,
    Extension(Host(host)): Extension<Host>,
    signed: Option<Extension<Signed>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let id = id
        .strip_suffix(".json")
        .ok_or_else(ApiError::dataset_not_found)?
        .to_string();
    let d = readable(&state, &id, &host).await?;
    let src = source_for(&state, &d).await?;
    let base = base_url(&state, &headers).ok_or_else(|| {
        ApiError::bad_request("Send a Host header or set GEO_PUBLIC_URL to build tile URLs.")
    })?;
    // A signed request gets its own signature back: it cannot be used to mint a longer one.
    let (exp, sig) = match signed {
        Some(Extension(s)) => (s.exp, s.sig),
        None => {
            let exp = sign::now() + state.config.tile_sig_ttl_secs;
            (
                exp,
                sign::sign(state.config.tile_signing_secret.as_bytes(), &id, exp, &host),
            )
        }
    };
    let url = format!(
        "{base}/v1/tiles/{}/{{z}}/{{x}}/{{y}}?exp={exp}&host={}&sig={sig}",
        sign::pct(&id),
        sign::pct(&host)
    );
    let mut tj = src.tilejson(&d, &[url]);
    if tj.get("bounds").is_none()
        && let Some(e) = d.extent.as_ref().filter(|e| e.len() == 4)
    {
        tj["bounds"] = json!(e);
    }
    Ok(json_response(tj, "private, max-age=60"))
}

fn json_response(v: Value, cache: &'static str) -> Response {
    let mut res = axum::Json(v).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

fn etag_of(data: &[u8]) -> String {
    let h = Sha256::digest(data);
    let hex: String = h[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("\"{hex}\"")
}

fn matches_etag(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .map(str::trim)
                .any(|t| t == "*" || t.trim_start_matches("W/") == etag)
        })
}

/// One vector tile (gzip MVT).
#[utoipa::path(
    get,
    path = "/v1/tiles/{id}/{z}/{x}/{y}",
    summary = "Vector tile",
    params(
        ("id" = String, Path, description = "Dataset ID"),
        ("z" = u8, Path, description = "Zoom"),
        ("x" = u32, Path, description = "Column"),
        ("y" = u32, Path, description = "Row"),
    ),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Gzip-compressed Mapbox vector tile", content_type = "application/vnd.mapbox-vector-tile"),
        (status = 204, description = "No tile at these coordinates"),
        (status = 304, description = "Not modified"),
        (status = 400, description = "Bad tile coordinates", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token or signature", body = crate::error::ErrorEnvelope),
        (status = 403, description = "Dataset belongs to another host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset, or it has no vector tiles", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn tile(
    State(state): State<AppState>,
    Extension(Host(host)): Extension<Host>,
    headers: HeaderMap,
    Path((id, z, x, y)): Path<(String, String, String, String)>,
) -> Result<Response, ApiError> {
    let bad = || ApiError::bad_request("Tile coordinates must be whole numbers.");
    let y = y
        .strip_suffix(".mvt")
        .or_else(|| y.strip_suffix(".pbf"))
        .unwrap_or(&y);
    let (z, x, y): (u8, u32, u32) = (
        z.parse().map_err(|_| bad())?,
        x.parse().map_err(|_| bad())?,
        y.parse().map_err(|_| bad())?,
    );
    let d = readable(&state, &id, &host).await?;
    let src = source_for(&state, &d).await?;
    let data = src.tile(&state, z, x, y).await.map_err(|e| {
        tracing::error!(id = %id, error = %e, "cannot read tile");
        ApiError::internal()
    })?;
    if data.is_empty() {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let etag = etag_of(&data);
    let mut res = if matches_etag(&headers, &etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let mut r = data.into_response();
        r.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/vnd.mapbox-vector-tile"),
        );
        r.headers_mut()
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        r
    };
    let h = res.headers_mut();
    h.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).expect("hex etag"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(TILE_CACHE_CONTROL),
    );
    h.insert(header::VARY, HeaderValue::from_static("Authorization"));
    Ok(res)
}
