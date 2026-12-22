//! `/v1/llm/*`: the prompt fragment and tool definitions a host gives its LLM, and the executor
//! that runs the tools. The executor calls the registry and `run_guarded` only; it runs no SQL of
//! its own.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use geo_llm::CONTRACT_VERSION;
use geo_llm::prompt::fragment;
use geo_llm::tools::{Format, render};
use geo_query::arrow::to_json_rows;
use geo_registry::{Dataset, Kind, brief};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::IntoParams;

use crate::access::readable;
use crate::app::AppState;
use crate::auth::Host;
use crate::error::ApiError;
use crate::geographies::{
    MatchRequest, SpatialJoinRequest, TOOL_ROWS, create_join, run_spatial_join,
};
use crate::geomatch_source::GuardedColumnSource;
use crate::query::{QueryOutcome, QueryRequest, run_guarded, to_api};
use crate::reaggregate::ReaggregateRequest;

/// Most rows a `run_sql` result returns inline. The engine is asked for one more row to tell
/// whether the result is over this limit.
pub const INLINE_ROWS: u32 = 20;

#[derive(Deserialize, IntoParams)]
pub struct PromptQuery {
    /// Comma-separated component names, for example `GeoMap,VectorLayer,MapLegend`.
    pub components: Option<String>,
}

/// The prompt fragment for the named map components, as plain text. The same inputs always give
/// the same bytes, so hosts can cache it as a prompt prefix.
#[utoipa::path(
    get,
    path = "/v1/llm/prompt",
    summary = "Prompt fragment for map components",
    params(PromptQuery),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Plain-text fragment. X-Contract-Version names the contract it was built from.", content_type = "text/plain"),
        (status = 400, description = "No components, or an unknown name", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn prompt(Query(q): Query<PromptQuery>) -> Result<Response, ApiError> {
    let names: Vec<String> = q
        .components
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let text = fragment(&names).map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            ),
            (
                HeaderName::from_static("x-contract-version"),
                HeaderValue::from_static(CONTRACT_VERSION),
            ),
        ],
        text,
    )
        .into_response())
}

#[derive(Deserialize, IntoParams)]
pub struct ToolsQuery {
    /// `openai` (default), `anthropic` or `mcp`.
    pub format: Option<String>,
}

/// The tool definitions in one format, sorted by name. The same format always gives the same
/// bytes.
#[utoipa::path(
    get,
    path = "/v1/llm/tools",
    summary = "Tool definitions",
    params(ToolsQuery),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "A JSON array of tool definitions in the format asked for", body = Object),
        (status = 400, description = "Unknown format", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn tools(Query(q): Query<ToolsQuery>) -> Result<Json<Value>, ApiError> {
    let format = match q.format.as_deref() {
        None => Format::OpenAi,
        Some(f) => Format::parse(f)
            .ok_or_else(|| ApiError::bad_request("format must be openai, anthropic or mcp."))?,
    };
    Ok(Json(render(format)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    kind: Option<String>,
    /// Only datasets owned by this host.
    host: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DescribeArgs {
    id: String,
    detail: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SqlArgs {
    sql: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RasterStatsArgs {
    raster: String,
    zones: String,
    stats: Vec<String>,
    band: Option<u32>,
    zone_field: Option<String>,
}

/// Checked for shape only: the call answers 501 until registration exists.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct RegisterArgs {
    name: String,
    location: String,
}

/// Arguments of a tool call. An empty body counts as `{}`.
fn args<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, ApiError> {
    let body: &[u8] = if body.iter().all(u8::is_ascii_whitespace) {
        b"{}"
    } else {
        body
    };
    serde_json::from_slice(body).map_err(|e| ApiError::bad_request(format!("Bad arguments: {e}.")))
}

/// Run one tool call for the calling host. The host comes from the token, never from the
/// arguments, and every registry and query call below is scoped to it.
#[utoipa::path(
    post,
    path = "/v1/llm/tools/{name}",
    summary = "Run a tool call",
    description = "Forward a model's tool call here. The body is the tool's arguments as JSON. list_datasets, describe_dataset, run_sql, spatial_join, match_geography, reaggregate and raster_stats answer with a result object; register_projection answers 501 until the projections card lands.",
    params(("name" = String, Path, description = "list_datasets, describe_dataset, run_sql, spatial_join, match_geography, reaggregate, raster_stats or register_projection")),
    request_body = Object,
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The tool result (kind: datasets, dataset, brief, rows, over_limit, spatial_join, geography_match or reaggregated)", body = Object),
        (status = 400, description = "Bad arguments, or a query that is rejected", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 403, description = "A dataset belongs to another host", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such tool, or no such dataset", body = crate::error::ErrorEnvelope),
        (status = 501, description = "Not available yet (register_projection)", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn call_tool(
    State(state): State<AppState>,
    axum::Extension(Host(host)): axum::Extension<Host>,
    Path(name): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    run_tool(&state, &host, &name, &body).await.map(Json)
}

/// Run one tool call for `host`. The HTTP route and the MCP endpoint both call this, so they give
/// the same results and the same errors. `body` is the tool's arguments as JSON; empty counts as
/// `{}`. The arguments stay bytes until a known tool parses them, so an unknown name answers 404
/// whatever the body holds.
pub async fn run_tool(
    state: &AppState,
    host: &str,
    name: &str,
    body: &[u8],
) -> Result<Value, ApiError> {
    match name {
        "list_datasets" => list_datasets(state, host, args(body)?).await,
        "describe_dataset" => describe_dataset(state, host, args(body)?).await,
        "run_sql" => run_sql(state, host, args(body)?).await,
        "spatial_join" => {
            let req: SpatialJoinRequest = args(body)?;
            let out = run_spatial_join(state, host, &req).await?;
            let mut v = serde_json::to_value(out).map_err(|_| ApiError::internal())?;
            v["kind"] = json!("spatial_join");
            Ok(v)
        }
        "match_geography" => match_geography(state, host, args(body)?).await,
        "reaggregate" => reaggregate(state, host, args(body)?).await,
        "raster_stats" => raster_stats(state, host, args(body)?).await,
        "register_projection" => {
            let _: RegisterArgs = args(body)?;
            Err(ApiError::new(
                StatusCode::NOT_IMPLEMENTED,
                "not_implemented",
                "Projection registration is not available yet.",
            ))
        }
        _ => Err(ApiError::not_found_with("No such tool.")),
    }
}

async fn list_datasets(state: &AppState, host: &str, a: ListArgs) -> Result<Value, ApiError> {
    let kind = match a.kind.as_deref() {
        None => None,
        Some(k) => Some(Kind::parse(k).ok_or_else(|| {
            ApiError::bad_request(
                "kind must be one of vector, points, raster, table, projection, boundary.",
            )
        })?),
    };
    let datasets = geo_registry::list(&state.pool, host, kind, a.host.as_deref())
        .await
        .map_err(crate::access::internal)?;
    let items: Vec<Value> = datasets
        .iter()
        .map(|d| json!({"id": d.id, "kind": d.kind.as_str(), "brief": brief::short(d)}))
        .collect();
    Ok(json!({"kind": "datasets", "datasets": items}))
}

async fn describe_dataset(
    state: &AppState,
    host: &str,
    a: DescribeArgs,
) -> Result<Value, ApiError> {
    let d: Dataset = readable(state, &a.id, host).await?;
    let full = match a.detail.as_deref() {
        None | Some("short") => false,
        Some("full") => true,
        Some(_) => return Err(ApiError::bad_request("detail must be short or full.")),
    };
    if full {
        let v = serde_json::to_value(brief::full(&d)).map_err(|_| ApiError::internal())?;
        return Ok(json!({"kind": "brief", "detail": "full", "brief": v}));
    }
    Ok(json!({
        "kind": "brief",
        "detail": "short",
        "id": d.id,
        "brief": brief::short(&d),
    }))
}

async fn run_sql(state: &AppState, host: &str, a: SqlArgs) -> Result<Value, ApiError> {
    let max = INLINE_ROWS.min(state.config.query_max_rows);
    let req = QueryRequest {
        sql: a.sql,
        datasets: Vec::new(),
        format: None,
        materialize: None,
        geometry_ref: None,
    };
    let result = match run_guarded(state, host, &req, max).await? {
        QueryOutcome::Rows(out) => {
            let timeout = state.config.query_timeout_ms;
            let rows =
                to_json_rows(&out.schema, &out.batches).map_err(|e| to_api(e, max, timeout))?;
            let geometry = out.geometry_columns.clone();
            let columns: Vec<String> = out
                .schema
                .fields()
                .iter()
                .map(|f| f.name().clone())
                .filter(|n| !geometry.contains(n))
                .collect();
            // Geometry is WKB in the engine's output. It never goes to the model.
            let rows: Vec<Value> = rows
                .into_iter()
                .map(|mut row| {
                    if let Some(m) = row.as_object_mut() {
                        for g in &geometry {
                            m.remove(g);
                        }
                    }
                    row
                })
                .collect();
            let count = rows.len();
            let mut summary = if count == 1 {
                "1 row inline.".to_string()
            } else {
                format!("{count} rows inline.")
            };
            if !geometry.is_empty() {
                summary.push_str(&format!(
                    " Geometry columns left out: {}.",
                    geometry.join(", ")
                ));
            }
            json!({
                "kind": "rows",
                "columns": columns,
                "rows": rows,
                "row_count": count,
                "geometry_columns_left_out": geometry,
                "summary": summary,
            })
        }
        QueryOutcome::Derived(d) => json!({
            "kind": "dataset",
            "dataset_id": d.dataset_id,
            "row_count": d.row_count,
            "expires_at": d.expires_at,
            "summary": format!("{} rows saved as dataset {}.", d.row_count, d.dataset_id),
        }),
        QueryOutcome::OverLimit => json!({
            "kind": "over_limit",
            "message": format!("Result over {max} rows; add a LIMIT or aggregate."),
        }),
    };
    Ok(result)
}

/// Zonal statistics for the model. The result is a saved dataset: its ID, row count and columns,
/// never its rows or geometry.
async fn raster_stats(state: &AppState, host: &str, a: RasterStatsArgs) -> Result<Value, ApiError> {
    let req = crate::raster::check_stats(a.zones, a.stats, a.band, a.zone_field)?;
    let result = crate::raster::run_stats(state, host, &a.raster, req).await?;
    Ok(json!({
        "kind": "dataset",
        "dataset_id": result.id,
        "name": result.name,
        "row_count": result.row_count,
        "columns": result.columns,
        "summary": format!(
            "{} zones saved as dataset {}, with {} for each zone. Columns: {}.",
            result.row_count,
            result.id,
            result.statistics.join(", "),
            result.columns.join(", ")
        ),
    }))
}

/// Match a column to a boundary. The result carries the codes from the match and no others: the
/// model never supplies a code. Rows beyond `TOOL_ROWS` stay in the join, queryable by its ID.
async fn match_geography(
    state: &AppState,
    host: &str,
    req: MatchRequest,
) -> Result<Value, ApiError> {
    let source = GuardedColumnSource { state };
    let view = create_join(state, &source, host, req).await?;
    let unmatched = view.unmatched_rows;
    let total = view.total_rows;
    let omitted = view.rows.len().saturating_sub(TOOL_ROWS);
    let rows: Vec<Value> = view
        .rows
        .iter()
        .take(TOOL_ROWS)
        .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
        .collect();
    Ok(json!({
        "kind": "geography_match",
        "join": view.join,
        "target": view.target,
        "level": view.level,
        "vintage": view.vintage,
        "unmatched_rows": unmatched,
        "total_rows": total,
        "rows": rows,
        "rows_omitted": omitted,
        "summary": format!(
            "{unmatched} of {total} rows did not match a {}. Use only the codes in this result; ask the user about the others.",
            view.level
        ),
    }))
}

/// Reaggregate a dataset to another boundary. The model gets the new dataset's ID and how it was
/// estimated, never its rows.
async fn reaggregate(
    state: &AppState,
    host: &str,
    req: ReaggregateRequest,
) -> Result<Value, ApiError> {
    let out = crate::reaggregate::run(state, host, req).await?;
    let summary = format!(
        "{} rows saved as dataset {}, {}. Show the values as estimates.",
        out.row_count,
        out.dataset_id,
        out.label.to_lowercase()
    );
    let mut v = serde_json::to_value(&out).map_err(|_| ApiError::internal())?;
    if let Some(m) = v.as_object_mut() {
        m.insert("kind".into(), json!("reaggregated"));
        m.insert("summary".into(), json!(summary));
    }
    Ok(v)
}
