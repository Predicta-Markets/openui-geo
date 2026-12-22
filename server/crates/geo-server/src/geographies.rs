//! Geography routes.
//!
//! Matching (OUG-29): a host matches the names in one of its columns to the codes of a boundary,
//! reads the result, and resolves the rows it did not match.
//!
//! Visibility: the source must be readable by the host (as for any dataset). A join is visible to
//! its owner and to hosts granted it; anyone else gets 404, the same as for an unknown join. Only
//! the owner changes a join (`PATCH`). Codes only ever come from the boundary, never from a model.
//!
//! Spatial join (OUG-30): `POST /v1/geographies/spatial-join` assigns each point of a dataset to
//! one area of a boundary, through the guarded query path in `geo-query`, and registers the
//! per-area result as a table dataset keyed by the boundary's code. Only the server builds the
//! join SQL; the request supplies dataset IDs, one boundary ID and aggregate names, which are
//! checked before they reach it.

use std::collections::HashMap;
use std::path::PathBuf;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use geo_query::QueryError;
use geo_query::arrow::to_json_rows;
use geo_query::duck::{self, Dataset as DuckDataset, Options};
use geo_query::join::{self, AggFn, Aggregate, JoinSpec, columns_sql, point_types};
use geo_registry::boundary::{self, Boundary};
use geo_registry::geomatch::matcher::{self, MatchRow};
use geo_registry::geomatch::status::{self, ACCEPT_ALL_THRESHOLD, Status};
use geo_registry::geomatch::store::{self, Action, JoinMeta, NewJoin};
use geo_registry::{Dataset, Kind, NewDataset, Source};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};

use crate::access::{internal, readable};
use crate::app::AppState;
use crate::auth::Host;
use crate::boundaries::api_error;
use crate::error::ApiError;
use crate::geomatch_source::{ColumnSource, GuardedColumnSource, check_column};
use crate::query::{rfc3339_in_days, to_api};

/// The most codes the picker returns.
pub const PICKER_LIMIT: i64 = 50;

/// Match a column of a dataset to the codes of a boundary.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MatchRequest {
    /// The dataset whose column holds the names, for example ds_stages_sample.
    pub dataset: String,
    /// The column with the names. It must be declared in the dataset's schema.
    pub column: String,
    /// The boundary ID to match to, for example bnd_ke_adm3_2022.
    pub target: String,
    /// Only names under this parent code (a code of the parent boundary, for example KE047A).
    pub parent_scope: Option<String>,
}

/// One decision a host makes on a join.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActionBody {
    /// Accept the suggestion for a value.
    Accept { value: String },
    /// Accept every suggestion at or above the threshold (0 to 1) that is not a tie.
    AcceptAllAbove { threshold: f64 },
    /// Choose a code of the target boundary for a value.
    Choose { value: String, code: String },
    /// Leave a value out of the map. The source data is not touched.
    LeaveOut { value: String },
}

#[derive(Debug, Serialize, ToSchema, PartialEq)]
pub struct CandidateView {
    pub code: String,
    pub name: Option<String>,
    pub score: f64,
}

/// One distinct value of the source column and its decision.
#[derive(Debug, Serialize, ToSchema, PartialEq)]
pub struct RowView {
    /// The value as it is in the source. Empty for a blank value.
    pub value: String,
    pub row_count: i64,
    /// auto, suggested, accepted, chosen, left_out or unmatched.
    pub status: String,
    pub code: Option<String>,
    pub name: Option<String>,
    pub confidence: Option<f64>,
    /// The best three candidates, best first.
    pub candidates: Vec<CandidateView>,
}

/// A join: its header counts, the target, and every row.
#[derive(Debug, Serialize, ToSchema)]
pub struct MatchView {
    /// The join dataset ID. Query it with `/v1/query` (`FROM ds_...`) once it is in the join.
    pub join: String,
    pub source: String,
    pub column: String,
    pub target: String,
    pub level: String,
    pub vintage: String,
    /// Rows that did not match a code yet: suggested or unmatched.
    pub unmatched_rows: i64,
    /// Every row of the source column.
    pub total_rows: i64,
    /// Suggestions at or above this confidence may be accepted in bulk.
    pub accept_all_threshold: f64,
    pub rows: Vec<RowView>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct CodesQuery {
    /// Case-insensitive text to find in a code or a name.
    pub q: Option<String>,
    /// At most 50. Defaults to 20.
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CodeItem {
    pub code: String,
    pub name: Option<String>,
    pub parent_code: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CodeList {
    pub codes: Vec<CodeItem>,
}

fn join_not_found() -> ApiError {
    ApiError::not_found_with("No such join.")
}

/// A join the host may read: its owner or a host it was granted to. Anyone else gets 404.
async fn visible_join(state: &AppState, id: &str, host: &str) -> Result<Dataset, ApiError> {
    let d = geo_registry::get(&state.pool, id)
        .await
        .map_err(internal)?
        .filter(store::is_join)
        .ok_or_else(join_not_found)?;
    let granted = geo_registry::is_granted(&state.pool, id, host)
        .await
        .map_err(internal)?;
    if geo_registry::can_read(&d, host, granted) {
        Ok(d)
    } else {
        Err(join_not_found())
    }
}

/// A join the host owns. Anyone else gets 404.
async fn owned_join(state: &AppState, id: &str, host: &str) -> Result<Dataset, ApiError> {
    let d = visible_join(state, id, host).await?;
    if d.owner_host == host {
        Ok(d)
    } else {
        Err(join_not_found())
    }
}

fn row_view(r: &MatchRow, names: &HashMap<&str, Option<&str>>) -> RowView {
    let name = r
        .code
        .as_deref()
        .and_then(|c| names.get(c).copied().flatten())
        .map(str::to_string);
    RowView {
        value: r.value.clone(),
        row_count: r.row_count,
        status: r.status.as_str().to_string(),
        code: r.code.clone(),
        name,
        confidence: r.confidence,
        candidates: r
            .candidates
            .iter()
            .map(|c| CandidateView {
                code: c.code.clone(),
                name: c.name.clone(),
                score: c.score,
            })
            .collect(),
    }
}

/// The view of a join, read from the registry and the decisions. Every reader goes through here.
async fn view_of(state: &AppState, join: &Dataset) -> Result<MatchView, ApiError> {
    let m: JoinMeta = store::meta(join).ok_or_else(join_not_found)?;
    let b: Boundary = boundary::get(&state.pool, &m.boundary)
        .await
        .map_err(api_error)?
        .ok_or_else(join_not_found)?;
    let mut conn = state
        .pool
        .acquire()
        .await
        .map_err(|_| ApiError::internal())?;
    let rows = store::rows(&mut conn, &join.id).await.map_err(api_error)?;
    drop(conn);
    let names = boundary::names_of(&state.pool, &m.boundary)
        .await
        .map_err(api_error)?;
    let name_of: HashMap<&str, Option<&str>> = names
        .iter()
        .map(|n| (n.code.as_str(), n.name.as_deref()))
        .collect();
    let counts: Vec<(i64, Status)> = rows.iter().map(|r| (r.row_count, r.status)).collect();
    let (unmatched_rows, total_rows) = status::header_counts(&counts);
    Ok(MatchView {
        join: join.id.clone(),
        source: m.source,
        column: m.column,
        target: m.boundary,
        level: b.spec.level,
        vintage: b.spec.vintage,
        unmatched_rows,
        total_rows,
        accept_all_threshold: ACCEPT_ALL_THRESHOLD,
        rows: rows.iter().map(|r| row_view(r, &name_of)).collect(),
    })
}

/// Match a source column to a boundary and store the result as a join. Takes the column reader as
/// a parameter so the route tests can use a fake; `create` passes the guarded implementation.
pub async fn create_join(
    state: &AppState,
    source: &dyn ColumnSource,
    host: &str,
    req: MatchRequest,
) -> Result<MatchView, ApiError> {
    let limit = state.config.query_max_rows;
    let ds = readable(state, &req.dataset, host).await?;
    check_column(&ds, &req.column)?;
    let target = readable(state, &req.target, host).await?;
    if target.kind != Kind::Boundary {
        return Err(ApiError::not_found_with("No such boundary."));
    }
    let b = boundary::get(&state.pool, &target.id)
        .await
        .map_err(api_error)?
        .ok_or_else(|| ApiError::not_found_with("No such boundary."))?;
    if req
        .parent_scope
        .as_deref()
        .is_some_and(|p| p.trim().is_empty())
    {
        return Err(ApiError::bad_request("parent_scope must not be empty."));
    }
    let values = source
        .distinct_values(host, &ds, &req.column, limit)
        .await?
        .ok_or_else(|| {
            ApiError::payload_too_large(format!(
                "The column has more distinct values than the limit of {limit}, so it cannot be matched in full. Narrow the dataset and try again."
            ))
        })?;
    let names = boundary::names_of(&state.pool, &target.id)
        .await
        .map_err(api_error)?;
    let rows = matcher::match_values(&values, &names, req.parent_scope.as_deref());
    let join_id = store::create(
        &state.pool,
        NewJoin {
            owner: host,
            source: &ds,
            column: &req.column,
            boundary: &target.id,
            join_key: &b.spec.code_field,
            rows: &rows,
        },
    )
    .await
    .map_err(api_error)?;
    let join = geo_registry::get(&state.pool, &join_id)
        .await
        .map_err(internal)?
        .ok_or_else(ApiError::internal)?;
    view_of(state, &join).await
}

/// Match a column to a boundary and store the result as a join dataset.
#[utoipa::path(
    post,
    path = "/v1/geographies/match",
    summary = "Match a column to a boundary",
    request_body = MatchRequest,
    security(("bearer" = [])),
    responses(
        (status = 201, description = "The join, with header counts and every row", body = MatchView),
        (status = 400, description = "Bad request: unknown column, bad parent scope, or a query error", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "The source dataset belongs to another host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset or boundary", body = crate::error::ErrorEnvelope),
        (status = 413, description = "More distinct values than the row limit", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Json(req): Json<MatchRequest>,
) -> Result<(StatusCode, Json<MatchView>), ApiError> {
    let source = GuardedColumnSource { state: &state };
    let view = create_join(&state, &source, &host, req).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// One join: its header counts and every row.
#[utoipa::path(
    get,
    path = "/v1/geographies/match/{join_id}",
    summary = "Get a match join",
    params(("join_id" = String, Path, description = "Join dataset ID")),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The join", body = MatchView),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such join, or not visible to this host", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn get_one(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Path(join_id): Path<String>,
) -> Result<Json<MatchView>, ApiError> {
    let join = visible_join(&state, &join_id, &host).await?;
    Ok(Json(view_of(&state, &join).await?))
}

/// Resolve one decision on a join. Only the owner may change a join.
#[utoipa::path(
    patch,
    path = "/v1/geographies/match/{join_id}",
    summary = "Resolve rows of a match join",
    params(("join_id" = String, Path, description = "Join dataset ID")),
    request_body = ActionBody,
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The join after the decision", body = MatchView),
        (status = 400, description = "Bad action, or a code that is not in the boundary", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such join, not owned by this host, or no such value", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn patch(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Path(join_id): Path<String>,
    Json(body): Json<ActionBody>,
) -> Result<Json<MatchView>, ApiError> {
    let join = owned_join(&state, &join_id, &host).await?;
    let action = match body {
        ActionBody::Accept { value } => Action::Accept { value },
        ActionBody::AcceptAllAbove { threshold } => {
            if !(0.0..=1.0).contains(&threshold) {
                return Err(ApiError::bad_request("threshold must be between 0 and 1."));
            }
            Action::AcceptAllAbove { threshold }
        }
        ActionBody::Choose { value, code } => {
            let m = store::meta(&join).ok_or_else(join_not_found)?;
            let known = boundary::has_code(&state.pool, &m.boundary, &code)
                .await
                .map_err(api_error)?;
            if !known {
                return Err(ApiError::bad_request(
                    "That code is not a code of this geography.",
                ));
            }
            Action::Choose { value, code }
        }
        ActionBody::LeaveOut { value } => Action::LeaveOut { value },
    };
    store::patch(&state.pool, &join_id, &host, &action)
        .await
        .map_err(api_error)?;
    let join = owned_join(&state, &join_id, &host).await?;
    Ok(Json(view_of(&state, &join).await?))
}

/// The codes of a boundary for the picker: searched by code or name, at most 50, never from a model.
#[utoipa::path(
    get,
    path = "/v1/boundaries/{id}/codes",
    summary = "Search the codes of a boundary",
    params(
        ("id" = String, Path, description = "Boundary ID"),
        CodesQuery,
    ),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Matching codes, sorted by code", body = CodeList),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "The boundary belongs to another host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such boundary", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn codes(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Path(id): Path<String>,
    Query(q): Query<CodesQuery>,
) -> Result<Json<CodeList>, ApiError> {
    let d = readable(&state, &id, &host).await?;
    if d.kind != Kind::Boundary {
        return Err(ApiError::not_found_with("No such boundary."));
    }
    let limit = q.limit.unwrap_or(20).clamp(1, PICKER_LIMIT);
    let text = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let rows = boundary::search_codes(&state.pool, &id, text, limit)
        .await
        .map_err(api_error)?;
    Ok(Json(CodeList {
        codes: rows
            .into_iter()
            .map(|n| CodeItem {
                code: n.code,
                name: n.name,
                parent_code: n.parent_code,
            })
            .collect(),
    }))
}

/// Rows a tool result carries inline. A join is larger than that stays queryable by its ID.
pub const TOOL_ROWS: usize = 200;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpatialJoinRequest {
    /// Points dataset ID: a file dataset with point geometry in EPSG:4326.
    pub points: String,
    /// Boundary ID to assign the points to.
    pub target: String,
    /// What to aggregate per area. Each `column` is a column of `points`. `count` counts its
    /// non-null values; `sum`, `mean` and `max` need a numeric column.
    #[serde(default)]
    pub aggregates: Vec<AggregateRequest>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AggregateRequest {
    /// A column of the points dataset.
    pub column: String,
    /// `count`, `sum`, `mean` or `max`.
    #[serde(rename = "fn")]
    pub func: String,
}

#[derive(Serialize, ToSchema)]
pub struct SpatialJoinResponse {
    /// The table dataset holding one row per area.
    pub dataset_id: String,
    /// Rows in the table: every area of the boundary, including areas with no points.
    pub row_count: i64,
    pub expires_at: String,
    pub summary: JoinSummary,
}

#[derive(Serialize, ToSchema)]
pub struct JoinSummary {
    pub points_total: i64,
    /// Points inside an area. A point on a shared edge is counted once, in the lowest-coded area.
    pub matched: i64,
    /// Points inside no area, including points without a geometry. They are not in the table.
    pub outside: i64,
    /// Areas of the boundary.
    pub areas: i64,
    /// Areas that hold at least one point.
    pub areas_with_points: i64,
}

fn unprocessable(code: &'static str, message: &str) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code, message)
}

/// The DuckDB name of an Arrow type, as the registry stores column types. Text is `varchar`.
fn duck_type_name(arrow: &str) -> String {
    match arrow {
        "Utf8" | "LargeUtf8" | "Utf8View" => "varchar".into(),
        "Int64" => "bigint".into(),
        "Int32" => "integer".into(),
        "Float64" => "double".into(),
        "Float32" => "float".into(),
        "Boolean" => "boolean".into(),
        other => other.to_ascii_lowercase(),
    }
}

fn view_name(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
}

/// Assign points to areas and register the per-area counts and aggregates as a table dataset.
#[utoipa::path(
    post,
    path = "/v1/geographies/spatial-join",
    summary = "Assign points to areas",
    request_body = SpatialJoinRequest,
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The table dataset ID, its row count and the summary of points inside and outside the areas", body = SpatialJoinResponse),
        (status = 400, description = "Request rejected (code query_rejected): unknown column, fn, or non-numeric column", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "A dataset belongs to another host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such dataset or boundary", body = crate::error::ErrorEnvelope),
        (status = 422, description = "Points not a file, not in EPSG:4326 or not points, or boundary has no joinable geometry", body = crate::error::ErrorEnvelope),
        (status = 504, description = "Timeout (code query_timeout)", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn spatial_join(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Json(req): Json<SpatialJoinRequest>,
) -> Result<Response, ApiError> {
    Ok(Json(run_spatial_join(&state, &host, &req).await?).into_response())
}

/// The join for `host`. The HTTP route and the `spatial_join` tool (HTTP and MCP) both call this.
pub async fn run_spatial_join(
    state: &AppState,
    host: &str,
    req: &SpatialJoinRequest,
) -> Result<SpatialJoinResponse, ApiError> {
    let cfg = &state.config;
    let (max_rows, timeout_ms) = (cfg.query_max_rows, cfg.query_timeout_ms);
    let api = |e: QueryError| to_api(e, max_rows, timeout_ms);

    let aggs = req
        .aggregates
        .iter()
        .map(|a| {
            Ok(Aggregate {
                column: a.column.clone(),
                func: AggFn::parse(&a.func).map_err(api)?,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;

    let points = readable(state, &req.points, host).await?;
    if !matches!(points.kind, Kind::Vector | Kind::Points) {
        return Err(api(QueryError::rejected(format!(
            "Dataset {} is not a points or vector dataset.",
            points.id
        ))));
    }
    if points.source != Source::Duckdb {
        return Err(api(QueryError::DatasetUnsupportedLocation(format!(
            "Dataset {} is not a file dataset; only file datasets can be joined for now.",
            points.id
        ))));
    }
    if points.crs_source.as_deref() != Some("EPSG:4326") {
        return Err(unprocessable(
            "dataset_unsupported_crs",
            "The points must be in EPSG:4326; reproject them before joining.",
        ));
    }

    let boundary = readable(state, &req.target, host).await?;
    if boundary.kind != Kind::Boundary {
        return Err(api(QueryError::rejected(format!(
            "{} is not a boundary.",
            boundary.id
        ))));
    }
    let spec = geo_registry::boundary::get(&state.pool, &boundary.id)
        .await
        .map_err(internal)?
        .ok_or_else(ApiError::dataset_not_found)?
        .spec;
    let Some(geometry_location) = spec.geometry_location.clone() else {
        return Err(unprocessable(
            "boundary_no_geometry",
            "boundary has no joinable geometry; register it again to join it.",
        ));
    };

    let Some(dir) = cfg.duckdb_extension_dir.as_deref() else {
        return Err(ApiError::unavailable());
    };
    let opts = Options {
        extension_dir: PathBuf::from(dir),
        timeout_ms,
        max_rows,
        max_estimated_rows: cfg.query_max_estimated_rows,
    };
    let points_location = crate::query_cache::local_location(state, &points)
        .await
        .map_err(api)?;
    // Server-chosen view names: the request never names a view, a file or a column in SQL.
    let pts = view_name("ds_pts");
    let bnd = view_name("ds_bnd");
    let sets = vec![
        DuckDataset {
            id: pts.clone(),
            location: points_location,
        },
        DuckDataset {
            id: bnd.clone(),
            location: geometry_location,
        },
    ];

    // The points' columns and geometry, read without rows, to check the request against.
    let probe = duck::run(&opts, sets.clone(), columns_sql(&pts).map_err(api)?.sql())
        .await
        .map_err(api)?;
    let point_geom = match probe.geometry_columns.as_slice() {
        [g] => g.clone(),
        [] => {
            return Err(api(QueryError::rejected(format!(
                "Dataset {} has no geometry column.",
                points.id
            ))));
        }
        _ => {
            return Err(api(QueryError::rejected(format!(
                "Dataset {} has more than one geometry column.",
                points.id
            ))));
        }
    };
    for a in &aggs {
        let field = probe
            .schema
            .fields()
            .iter()
            .find(|f| f.name() == &a.column)
            .ok_or_else(|| {
                api(QueryError::rejected(format!(
                    "Column {} is not in dataset {}.",
                    a.column, points.id
                )))
            })?;
        if a.column == point_geom {
            return Err(api(QueryError::rejected(
                "The geometry column cannot be aggregated.",
            )));
        }
        if a.func.needs_number() && !field.data_type().is_numeric() {
            return Err(api(QueryError::rejected(format!(
                "{} needs a numeric column; {} is not one.",
                a.func.name(),
                a.column
            ))));
        }
    }

    // Every point must be a point (missing geometries are counted as outside, not refused).
    let types = duck::run(
        &opts,
        sets.clone(),
        point_types(&pts, &point_geom).map_err(api)?.sql(),
    )
    .await
    .map_err(api)?;
    let rows = to_json_rows(&types.schema, &types.batches).map_err(api)?;
    let all_points = rows.iter().all(|r| {
        r["geometry_type"]
            .as_str()
            .is_some_and(|t| t.to_ascii_uppercase().contains("POINT"))
    });
    if !all_points {
        return Err(unprocessable(
            "dataset_unsupported_geometry",
            "The dataset must hold points to be joined.",
        ));
    }

    let join = JoinSpec {
        points: &pts,
        point_geom: &point_geom,
        boundary: &bnd,
        key: &spec.code_field,
        aggregates: &aggs,
    };
    let join_sql = join::spatial_join(&join).map_err(api)?;
    let summary_sql = join::spatial_join_summary(&join).map_err(api)?;

    let out = duck::run(&opts, sets.clone(), summary_sql.sql())
        .await
        .map_err(api)?;
    let summary_rows = to_json_rows(&out.schema, &out.batches).map_err(api)?;
    let row = summary_rows.first().ok_or_else(ApiError::internal)?;
    let count = |k: &str| row[k].as_i64().unwrap_or(0);
    let points_total = count("points_total");
    let matched = count("matched");
    let summary = JoinSummary {
        points_total,
        matched,
        outside: points_total - matched,
        areas: count("areas"),
        areas_with_points: count("areas_with_points"),
    };

    let id = format!("ds_{}", uuid::Uuid::new_v4().simple());
    let m = duck::materialize(
        &opts,
        sets,
        join_sql.sql(),
        PathBuf::from(&cfg.query_derived_dir),
        format!("{id}.parquet"),
    )
    .await
    .map_err(api)?;
    // The written file's own column types (materialize records geometry only), so the key's type
    // is known to the registry.
    let out_view = view_name("ds_out");
    let written = duck::run(
        &opts,
        vec![DuckDataset {
            id: out_view.clone(),
            location: m.path.to_string_lossy().to_string(),
        }],
        columns_sql(&out_view).map_err(api)?.sql(),
    )
    .await
    .map_err(api)?;
    let columns: Vec<serde_json::Value> = written
        .schema
        .fields()
        .iter()
        .map(|f| json!({"name": f.name(), "type": duck_type_name(&f.data_type().to_string())}))
        .collect();
    let expires_at = rfc3339_in_days(cfg.query_derived_ttl_days);
    let new = NewDataset {
        id: id.clone(),
        kind: Kind::Table,
        source: Source::Duckdb,
        name: format!("{} by {}", points.name, boundary.name),
        location: m.path.to_string_lossy().to_string(),
        tiles_path: None,
        geometry_ref: Some(json!({"boundary": boundary.id, "join_key": spec.code_field})),
        crs_source: None,
        schema: json!({ "columns": columns }),
        provenance: json!({ "derived_from": [points.id, boundary.id], "join": "spatial_join" }),
        owner_host: host.to_string(),
        expires_at: Some(expires_at.clone()),
        pinned: false,
        // geo-server owns the file; OUG-8 moves managed files to S3.
        managed: true,
        row_count: Some(m.rows),
        extent: None,
        stats: None,
    };
    if let Err(e) = geo_registry::insert(&state.pool, &new).await {
        let _ = std::fs::remove_file(&m.path);
        return Err(internal(e));
    }
    Ok(SpatialJoinResponse {
        dataset_id: id,
        row_count: m.rows,
        expires_at,
        summary,
    })
}
