use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderName, HeaderValue, Method, Request, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use serde::Serialize;
use sqlx::PgPool;
use std::time::Instant;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::trace::TraceLayer;
use utoipa::{OpenApi, ToSchema};

use crate::auth::{self, Authenticator};
use crate::boundaries;
use crate::config::Config;
use crate::crosswalks;
use crate::datasets;
use crate::error::ApiError;
use crate::geographies;
use crate::jobs;
use crate::llm;
use crate::openapi::ApiDoc;
use crate::projection_source::ProjectionSource;
use crate::projections;
use crate::raster;
use crate::ratelimit::{Bucket, Limits};
use crate::telemetry;
use crate::tiles;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub pool: PgPool,
    /// Live PostGIS sources: one pool per configured connection (OUG-23).
    pub pg: HashMap<String, PgPool>,
    /// Removes stored files of managed datasets on delete and expiry.
    pub store: Arc<dyn geo_registry::FileStore>,
    /// Fetches projection files by URL.
    pub projections: Arc<dyn ProjectionSource>,
    /// Opened tile sources.
    pub tiles: Arc<geo_tiles::SourceCache>,
    /// Per-host rate limits. `build_router` sets them from the config; `Default` is all off.
    pub limits: Arc<Limits>,
}

#[derive(Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: String,
    /// `up` or `down` for the raster sidecar, present only when `GEO_RASTER_URL` is set.
    /// It never carries the sidecar URL or any error text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raster: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct VersionResponse {
    pub version: String,
    pub git_sha: String,
    /// The `@levdex/openui-geo` contract version this server embeds (`/v1/llm/prompt`).
    pub contract_version: String,
}

/// Liveness and database readiness, plus the raster sidecar when it is configured. Open: no token
/// needed. A down sidecar is reported, not fatal: the answer stays 200 while the database is up.
#[utoipa::path(
    get,
    path = "/health",
    summary = "Health check",
    responses(
        (status = 200, description = "Service and database are up", body = HealthResponse),
        (status = 503, description = "Database is not reachable", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn health(State(state): State<AppState>) -> Result<Json<HealthResponse>, ApiError> {
    match sqlx::query("SELECT 1").execute(&state.pool).await {
        Ok(_) => {
            let raster = match state.config.raster_url.as_deref() {
                Some(base) => Some(crate::raster::sidecar_status(base).await.to_string()),
                None => None,
            };
            Ok(Json(HealthResponse {
                status: "ok".into(),
                raster,
            }))
        }
        Err(e) => {
            tracing::warn!(error = %e, "health check failed");
            Err(ApiError::unavailable())
        }
    }
}

/// Package version and git commit.
#[utoipa::path(
    get,
    path = "/v1/version",
    summary = "Server version",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Version", body = VersionResponse),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn version() -> Json<VersionResponse> {
    Json(VersionResponse {
        version: env!("CARGO_PKG_VERSION").to_string(),
        git_sha: env!("GEO_BUILD_SHA").to_string(),
        contract_version: geo_llm::CONTRACT_VERSION.to_string(),
    })
}

/// The OpenAPI document. Open: no token needed.
#[utoipa::path(
    get,
    path = "/openapi.json",
    summary = "OpenAPI document",
    responses((status = 200, description = "OpenAPI 3 document", content_type = "application/json"))
)]
pub async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

/// A small page that lists the routes. Open: no token needed.
#[utoipa::path(
    get,
    path = "/docs",
    summary = "API docs page",
    responses((status = 200, description = "HTML page", content_type = "text/html"))
)]
pub async fn docs() -> Html<&'static str> {
    Html(include_str!("docs.html"))
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}

/// One route: its path, the methods it declares, and its handler. The methods are declared here
/// because a `MethodRouter` cannot list its own methods. The permissions test sends every declared
/// method and fails on a 405, so a declaration that drifts from the router cannot pass.
pub struct Route {
    pub path: &'static str,
    pub methods: &'static [&'static str],
    handler: MethodRouter<AppState>,
}

/// Every route in one table: the router is built from it and the OpenAPI and permissions tests
/// read it. `max_upload_bytes` and `boundary_max_bytes` are the body limits of the two upload routes.
fn route_table(max_upload_bytes: usize, boundary_max_bytes: usize) -> Vec<Route> {
    let route = |path, methods, handler| Route {
        path,
        methods,
        handler,
    };
    vec![
        route("/health", &["GET"], get(health)),
        route("/v1/version", &["GET"], get(version)),
        // Only this route takes uploads: axum's default 2 MB limit stays everywhere else.
        route(
            "/v1/datasets",
            &["GET", "POST"],
            get(datasets::list)
                .post(datasets::create)
                .layer(DefaultBodyLimit::max(max_upload_bytes)),
        ),
        route("/v1/jobs/{id}", &["GET"], get(jobs::get_one)),
        route(
            "/v1/datasets/{id}",
            &["GET", "DELETE"],
            get(datasets::get_one).delete(datasets::delete_one),
        ),
        route("/v1/datasets/{id}/pin", &["POST"], post(datasets::pin)),
        route("/v1/datasets/{id}/brief", &["GET"], get(datasets::brief)),
        route("/v1/projections", &["POST"], post(projections::register)),
        // axum cannot put a suffix after a parameter: `{id}` here is `ds_x.json`.
        route("/v1/tiles/{id}", &["GET"], get(tiles::tilejson)),
        route("/v1/tiles/{id}/{z}/{x}/{y}", &["GET"], get(tiles::tile)),
        route("/v1/raster/{id}/stats", &["POST"], post(raster::stats)),
        route("/v1/query", &["POST"], post(crate::query::query)),
        route("/v1/llm/prompt", &["GET"], get(llm::prompt)),
        route("/v1/llm/tools", &["GET"], get(llm::tools)),
        route("/v1/llm/tools/{name}", &["POST"], post(llm::call_tool)),
        route(
            "/v1/geographies/reaggregate",
            &["POST"],
            post(crate::reaggregate::reaggregate),
        ),
        route(
            "/v1/boundaries",
            &["GET", "POST"],
            get(boundaries::list)
                .post(boundaries::register)
                .layer(DefaultBodyLimit::max(boundary_max_bytes)),
        ),
        route(
            "/v1/boundaries/{id}/rollup",
            &["POST"],
            post(boundaries::rollup),
        ),
        route(
            "/v1/crosswalks",
            &["POST"],
            post(crosswalks::register).layer(DefaultBodyLimit::max(boundary_max_bytes)),
        ),
        route(
            "/v1/geographies/spatial-join",
            &["POST"],
            post(geographies::spatial_join),
        ),
        route(
            "/v1/geographies/match",
            &["POST"],
            post(geographies::create),
        ),
        route(
            "/v1/geographies/match/{join_id}",
            &["GET", "PATCH"],
            get(geographies::get_one).patch(geographies::patch),
        ),
        route(
            "/v1/boundaries/{id}/codes",
            &["GET"],
            get(geographies::codes),
        ),
        route("/openapi.json", &["GET"], get(openapi_json)),
        route("/docs", &["GET"], get(docs)),
    ]
}

/// The distinct route paths, in table order.
pub fn route_paths() -> Vec<&'static str> {
    route_table(usize::MAX, usize::MAX)
        .into_iter()
        .map(|r| r.path)
        .collect()
}

/// Every (method, path) the route table declares. The permissions test checks each one.
pub fn route_methods() -> Vec<(&'static str, &'static str)> {
    route_table(usize::MAX, usize::MAX)
        .into_iter()
        .flat_map(|r| r.methods.iter().map(move |m| (*m, r.path)))
        .collect()
}

fn valid_request_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

async fn request_id(mut req: Request<Body>, next: Next) -> Response {
    let id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| valid_request_id(s))
        .map(str::to_string)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let value = HeaderValue::from_str(&id).expect("validated request id");
    req.headers_mut().insert("x-request-id", value.clone());
    let mut res = next.run(req).await;
    res.headers_mut().insert("x-request-id", value);
    res
}

/// axum answers a wrong method with an empty 405; give it the error shape.
async fn shape_method_not_allowed(res: Response) -> Response {
    if res.status() != StatusCode::METHOD_NOT_ALLOWED
        || res.headers().contains_key(header::CONTENT_TYPE)
    {
        return res;
    }
    let allow = res.headers().get(header::ALLOW).cloned();
    let mut shaped = ApiError::method_not_allowed().into_response();
    if let Some(allow) = allow {
        shaped.headers_mut().insert(header::ALLOW, allow);
    }
    shaped
}

/// Limits from `GEO_RATE_LIMIT_*`, applied to every router built from this state.
async fn rate_limit(State(limits): State<Arc<Limits>>, req: Request<Body>, next: Next) -> Response {
    let path = req.uri().path();
    // `/health` is exempt. Open routes have no host, and the auth layer outside this one has
    // already refused anything protected without a token.
    if path == "/health" {
        return next.run(req).await;
    }
    let Some(host) = req.extensions().get::<auth::Host>().map(|h| h.0.clone()) else {
        return next.run(req).await;
    };
    let bucket = if path.starts_with("/v1/tiles/") {
        Bucket::Tile
    } else {
        Bucket::Api
    };
    match limits.request(bucket, &host, Instant::now()) {
        Ok(()) => next.run(req).await,
        Err(wait) => ApiError::rate_limited(wait).into_response(),
    }
}

pub fn build_router(mut state: AppState) -> Router {
    state.limits = Arc::new(Limits::from_config(&state.config));
    let limits = state.limits.clone();
    let auth = Arc::new(
        Authenticator::new(&state.config.tokens)
            .with_signing(state.config.tile_signing_secret.as_bytes()),
    );
    let origins: Vec<HeaderValue> = state
        .config
        .cors_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    let cors = (!origins.is_empty()).then(|| {
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
            .expose_headers([HeaderName::from_static("x-request-id")])
    });

    let mut router = axum::Router::<AppState>::new();
    for route in route_table(
        state.config.max_upload_bytes as usize,
        state.config.boundary_max_bytes as usize,
    ) {
        router = router.route(route.path, route.handler);
    }
    // `/mcp` is not in the route table: that table is state-free and the OpenAPI test reads it
    // without state. Mounted here, the layers below (auth, panic, trace, request id, CORS) wrap it.
    router
        .nest_service("/mcp", crate::mcp::service(state.clone()))
        .fallback(not_found)
        .layer(middleware::map_response(shape_method_not_allowed))
        // Inside the auth layer, so it reads the host the token verified.
        .layer(middleware::from_fn_with_state(limits, rate_limit))
        .layer(middleware::from_fn_with_state(auth, auth::require_token))
        .layer(CatchPanicLayer::custom(|_| {
            ApiError::internal().into_response()
        }))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(telemetry::make_span)
                .on_request(())
                .on_response(telemetry::on_response)
                .on_failure(()),
        )
        .layer(middleware::from_fn(request_id))
        .layer(tower::util::option_layer(cors))
        .with_state(state)
}

pub type Router = axum::Router<()>;
