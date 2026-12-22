//! Tile routes: TileJSON and tiles for a dataset the host may read. Raster datasets are proxied
//! to the TiTiler sidecar (see `raster`); every other dataset is served as gzip MVT.
//! Auth is the bearer token, or a short-lived signed URL (see `sign`); either way the host
//! goes through the registry permission check on every request.

use axum::Extension;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use geo_registry::{Dataset, Kind, Source};
use geo_tiles::postgis::{self, PostgisFunction, PostgisTable};
use geo_tiles::{SourceSettings, TileError, TileSource};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::access::readable;
use crate::app::AppState;
use crate::auth::{Host, Signed};
use crate::error::ApiError;
use crate::raster;
use crate::sign;

const TILE_CACHE_CONTROL: &str = "private, max-age=3600";
const TILEJSON_CACHE_CONTROL: &str = "private, max-age=60";

fn settings(state: &AppState) -> SourceSettings {
    let c = &state.config;
    SourceSettings {
        allowed_prefixes: c.allowed_source_prefixes.clone(),
        s3_endpoint: c.s3.endpoint_url.clone(),
        s3_bucket: c.s3.bucket.clone(),
        s3_region: c.s3.region.clone(),
        s3_access_key_id: c.s3.access_key_id.clone(),
        s3_secret_access_key: c.s3.secret_access_key.clone(),
        allow_private: c.allow_private_sources.clone(),
    }
}

/// Where a dataset's tiles come from. PostGIS providers carry the pool they read through: the
/// app's pool for geo_data datasets, the connection's pool for live sources (OUG-23).
enum Provider {
    Pmtiles(TileSource),
    Postgis(PostgisTable, postgis::TableInfo, PgPool),
    Function(PostgisFunction, PgPool),
}

impl Provider {
    fn tilejson(&self, d: &Dataset, tiles: &[String]) -> Value {
        let layers = match self {
            Provider::Pmtiles(src) => return src.tilejson(&d.name, tiles),
            Provider::Postgis(t, info, _) => postgis::vector_layers(t, info),
            // A tile function has no table catalog to describe its fields.
            Provider::Function(..) => json!([]),
        };
        let mut tj = json!({
            "tilejson": "3.0.0",
            "name": d.name,
            "scheme": "xyz",
            "format": "pbf",
            "tiles": tiles,
            "minzoom": 0,
            "maxzoom": 14,
            "vector_layers": layers,
        });
        if let Some(e) = d.extent.as_ref().filter(|e| e.len() == 4) {
            tj["bounds"] = json!(e);
        }
        tj
    }

    /// Gzip MVT bytes, empty when there is no tile.
    async fn tile(&self, z: u8, x: u32, y: u32) -> Result<Vec<u8>, TileError> {
        let raw = match self {
            Provider::Pmtiles(src) => return Ok(src.tile(z, x, y).await?.data),
            Provider::Postgis(t, info, pool) => postgis::tile(pool, t, info, z, x, y).await?,
            Provider::Function(f, pool) => postgis::function_tile(pool, f, z, x, y).await?,
        };
        Ok(if raw.is_empty() {
            raw
        } else {
            geo_tiles::gzip(&raw)
        })
    }
}

/// The pool a PostGIS dataset is read through: the app's pool for geo_data datasets, the
/// connection's pool for a live source. A connection removed from the config since registration
/// answers 503.
fn pool_for(state: &AppState, d: &Dataset) -> Result<PgPool, ApiError> {
    match d.connection.as_deref() {
        None => Ok(state.pool.clone()),
        Some(name) => {
            // The dataset's owner must still be in the connection's host scope (OUG-47).
            if !state.config.connection_serves(name, &d.owner_host) {
                tracing::error!(id = %d.id, connection = %name, "live source connection does not serve the dataset's host");
                return Err(ApiError::unavailable());
            }
            state.pg.get(name).cloned().ok_or_else(|| {
                tracing::error!(id = %d.id, connection = %name, "live source connection is not configured");
                ApiError::unavailable()
            })
        }
    }
}

/// Cache age in seconds for a live source (OUG-23): the dataset's `max_age`, else its connection's
/// default, else 60. `None` for every other dataset, which keeps its existing headers.
fn live_max_age(state: &AppState, d: &Dataset) -> Option<u32> {
    let conn = d.connection.as_deref()?;
    Some(
        d.max_age
            .map(|m| m as u32)
            .or_else(|| {
                state
                    .config
                    .pg_connections
                    .get(conn)
                    .and_then(|c| c.max_age)
            })
            .unwrap_or(60),
    )
}

fn tile_cache(state: &AppState, d: &Dataset) -> String {
    match live_max_age(state, d) {
        Some(s) => format!("private, max-age={s}"),
        None => TILE_CACHE_CONTROL.to_string(),
    }
}

fn tilejson_cache(state: &AppState, d: &Dataset) -> String {
    match live_max_age(state, d) {
        Some(s) => format!("private, max-age={s}"),
        None => TILEJSON_CACHE_CONTROL.to_string(),
    }
}

async fn source_for(state: &AppState, d: &Dataset) -> Result<Provider, ApiError> {
    let fail = |e: TileError| {
        match &e {
            TileError::NotAllowed(_) => {
                tracing::warn!(id = %d.id, "tile source location not allowed")
            }
            TileError::PrivateAddress => {
                tracing::warn!(id = %d.id, "tile source resolves to a private address")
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
            let pool = pool_for(state, d)?;
            if d.is_postgis_function() {
                let f = PostgisFunction::parse(&d.location).map_err(fail)?;
                return Ok(Provider::Function(f, pool));
            }
            let t = PostgisTable::parse(&d.location, d.geometry_ref.as_ref()).map_err(fail)?;
            let info = postgis::describe(&pool, &t).await.map_err(fail)?;
            Ok(Provider::Postgis(t, info, pool))
        }
        // A dataset that keeps drawing tiles beside its GeoParquet: a managed vector or points upload
        // (the PMTiles made at registration) or a statistics result (`raster::stats`). Any DuckDB
        // dataset with a `tiles_path` is served; one without answers 404.
        Source::Duckdb => match d.tiles_path.as_deref() {
            Some(tiles) => state
                .tiles
                .get(&d.id, tiles, &settings(state))
                .await
                .map(Provider::Pmtiles)
                .map_err(fail),
            None => Err(ApiError::no_tiles()),
        },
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

/// TileJSON for a dataset. Vector datasets get signed tile URLs; raster datasets get a template
/// carrying the validated `colormap`, `rescale` and `expression`, fetched with the bearer token.
/// axum 0.8 does not allow a parameter followed by a literal in one segment, so `{id}` here is
/// `ds_x.json` and the suffix is read in the handler.
#[utoipa::path(
    get,
    path = "/v1/tiles/{id}",
    summary = "TileJSON",
    params(
        ("id" = String, Path, description = "Dataset ID followed by .json, for example ds_wards.json"),
        ("colormap" = Option<String>, Query, description = "Raster only: blues, viridis, rdbu or openui"),
        ("rescale" = Option<String>, Query, description = "Raster only: value range as min,max"),
        ("expression" = Option<String>, Query, description = "Raster only: band maths, as for tiles"),
    ),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "TileJSON. Vector: bounds, zoom range, vector_layers and signed tile URLs. Raster: bounds, zoom range and a tile template on geo-server", body = Object),
        (status = 400, description = "Bad raster parameter", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token or signature", body = crate::error::ErrorEnvelope),
        (status = 403, description = "Dataset is not visible to this host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset, or it has no tiles", body = crate::error::ErrorEnvelope),
        (status = 502, description = "Raster tile service failed", body = crate::error::ErrorEnvelope),
        (status = 503, description = "Raster only: GEO_PUBLIC_URL or GEO_RASTER_URL is not set, or the tile service is not reachable", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn tilejson(
    State(state): State<AppState>,
    Extension(Host(host)): Extension<Host>,
    signed: Option<Extension<Signed>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiError> {
    let id = id
        .strip_suffix(".json")
        .ok_or_else(ApiError::dataset_not_found)?
        .to_string();
    let d = readable(&state, &id, &host).await?;
    if d.kind == Kind::Raster {
        return raster::tilejson(&state, &d, raw).await;
    }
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
    Ok(json_response(tj, &tilejson_cache(&state, &d)))
}

fn json_response(v: Value, cache: &str) -> Response {
    let mut res = axum::Json(v).into_response();
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_str(cache).expect("cache header is ASCII"),
    );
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

/// One tile: gzip MVT for a vector dataset, a PNG from the sidecar for a raster dataset.
#[utoipa::path(
    get,
    path = "/v1/tiles/{id}/{z}/{x}/{y}",
    summary = "Tile",
    params(
        ("id" = String, Path, description = "Dataset ID"),
        ("z" = u8, Path, description = "Zoom (raster: 0 to 24)"),
        ("x" = u32, Path, description = "Column"),
        ("y" = u32, Path, description = "Row"),
        ("colormap" = Option<String>, Query, description = "Raster only: blues, viridis, rdbu or openui"),
        ("rescale" = Option<String>, Query, description = "Raster only: value range as min,max"),
        ("expression" = Option<String>, Query, description = "Raster only: band maths over b1, b2, ... with + - * / and parentheses"),
    ),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Gzip-compressed Mapbox vector tile; for a raster dataset an image/png tile", content_type = "application/vnd.mapbox-vector-tile"),
        (status = 204, description = "No vector tile at these coordinates"),
        (status = 304, description = "Not modified"),
        (status = 400, description = "Bad tile coordinates or raster parameter", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token or signature", body = crate::error::ErrorEnvelope),
        (status = 403, description = "Dataset is not visible to this host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset, or it has no tiles", body = crate::error::ErrorEnvelope),
        (status = 502, description = "Raster tile service failed", body = crate::error::ErrorEnvelope),
        (status = 503, description = "Raster tile service is not reachable or not configured", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn tile(
    State(state): State<AppState>,
    Extension(Host(host)): Extension<Host>,
    headers: HeaderMap,
    Path((id, z, x, y)): Path<(String, String, String, String)>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiError> {
    let d = readable(&state, &id, &host).await?;
    if d.kind == Kind::Raster {
        return raster::tile(&state, &d, (&z, &x, &y), raw).await;
    }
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
    let cache = tile_cache(&state, &d);
    let src = source_for(&state, &d).await?;
    let data = src.tile(z, x, y).await.map_err(|e| {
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
        HeaderValue::from_str(&cache).expect("cache header is ASCII"),
    );
    h.insert(header::VARY, HeaderValue::from_static("Authorization"));
    Ok(res)
}
