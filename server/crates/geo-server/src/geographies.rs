//! `POST /v1/geographies/spatial-join`: assigns each point of a dataset to one area of a boundary,
//! through the guarded query path in `geo-query`, and registers the per-area result as a table
//! dataset keyed by the boundary's code. Only the server builds the join SQL; the request supplies
//! dataset IDs, one boundary ID and aggregate names, which are checked before they reach it.

use std::path::PathBuf;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use geo_query::QueryError;
use geo_query::arrow::to_json_rows;
use geo_query::duck::{self, Dataset as DuckDataset, Options};
use geo_query::join::{self, AggFn, Aggregate, JoinSpec, columns_sql, point_types};
use geo_registry::{Kind, NewDataset, Source};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::app::AppState;
use crate::auth::Host;
use crate::datasets::readable;
use crate::error::ApiError;
use crate::query::{internal, rfc3339_in_days, to_api};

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
    };
    // Server-chosen view names: the request never names a view, a file or a column in SQL.
    let pts = view_name("ds_pts");
    let bnd = view_name("ds_bnd");
    let sets = vec![
        DuckDataset {
            id: pts.clone(),
            location: points.location.clone(),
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
