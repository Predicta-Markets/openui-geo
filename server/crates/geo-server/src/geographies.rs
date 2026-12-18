//! Geography matching routes (OUG-29). A host matches the names in one of its columns to the codes
//! of a boundary, reads the result, and resolves the rows it did not match.
//!
//! Visibility: the source must be readable by the host (as for any dataset). A join is visible to
//! its owner and to hosts granted it; anyone else gets 404, the same as for an unknown join. Only
//! the owner changes a join (`PATCH`). Codes only ever come from the boundary, never from a model.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use geo_registry::boundary::{self, Boundary};
use geo_registry::geomatch::matcher::{self, MatchRow};
use geo_registry::geomatch::status::{self, ACCEPT_ALL_THRESHOLD, Status};
use geo_registry::geomatch::store::{self, Action, JoinMeta, NewJoin};
use geo_registry::{Dataset, Kind};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::app::AppState;
use crate::auth::Host;
use crate::boundaries::api_error;
use crate::datasets::{internal, readable};
use crate::error::ApiError;
use crate::geomatch_source::{ColumnSource, GuardedColumnSource, check_column};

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
