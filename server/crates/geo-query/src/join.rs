//! Point-in-area joins: the SQL that assigns each point to one boundary and aggregates per area.
//!
//! The SQL is built here, from server-chosen view names and identifiers the caller has already
//! checked against the dataset's schema. Every identifier is quoted, and the result still goes
//! through [`validate`], so it is held to the same rules as model-written SQL. No request text
//! is ever spliced in unquoted.

use crate::error::QueryError;
use crate::guard::{Validated, validate};

/// The aggregate functions a join accepts. A closed set: anything else is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggFn {
    /// Non-null values of the column in the area.
    Count,
    Sum,
    Mean,
    Max,
}

impl AggFn {
    /// Parses the request's `fn`. Unknown names are refused with the list that is allowed.
    pub fn parse(s: &str) -> Result<Self, QueryError> {
        match s {
            "count" => Ok(AggFn::Count),
            "sum" => Ok(AggFn::Sum),
            "mean" => Ok(AggFn::Mean),
            "max" => Ok(AggFn::Max),
            other => Err(QueryError::rejected(format!(
                "fn must be count, sum, mean or max; got {other:?}."
            ))),
        }
    }

    /// The name used in the output column: `sum_registrations`.
    pub fn name(self) -> &'static str {
        match self {
            AggFn::Count => "count",
            AggFn::Sum => "sum",
            AggFn::Mean => "mean",
            AggFn::Max => "max",
        }
    }

    /// Whether the column must be numeric. `count` works on any column.
    pub fn needs_number(self) -> bool {
        !matches!(self, AggFn::Count)
    }

    fn sql(self, arg: &str) -> String {
        match self {
            AggFn::Count => format!("count({arg})"),
            AggFn::Sum => format!("sum({arg})"),
            AggFn::Mean => format!("avg({arg})"),
            AggFn::Max => format!("max({arg})"),
        }
    }
}

/// One aggregate: a column of the points dataset and the function to apply to it per area.
#[derive(Debug, Clone)]
pub struct Aggregate {
    /// A column of the points dataset, already checked against its schema by the caller.
    pub column: String,
    pub func: AggFn,
}

/// What to join. The two views are server-chosen `ds_*` names registered with DuckDB by the
/// caller; `boundary` must expose `code` and `geometry` columns.
#[derive(Debug, Clone)]
pub struct JoinSpec<'a> {
    /// View of the points dataset.
    pub points: &'a str,
    /// The point geometry column of the points dataset.
    pub point_geom: &'a str,
    /// View of the boundary geometry (columns `code` and `geometry`).
    pub boundary: &'a str,
    /// Name of the output key column: the boundary's code field.
    pub key: &'a str,
    pub aggregates: &'a [Aggregate],
}

/// A point is inside an area when its distance to the area is below this (degrees, about 0.1 mm).
/// A closed polygon covers its boundary, so a point on a shared edge is at distance 0 from both
/// areas. `ST_Covers` is the exact predicate, but the spatial extension in the pinned DuckDB build
/// aborts on a join that uses it, so the join uses the distance test instead.
pub const COVERS_TOLERANCE_SQL: &str = "0.000000001";

/// Output column names the join always writes, so aggregates may not reuse them.
pub const POINT_COUNT: &str = "point_count";

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The output name of an aggregate: `sum_registrations`.
pub fn aggregate_name(a: &Aggregate) -> String {
    format!("{}_{}", a.func.name(), a.column)
}

/// Checks the output names: no duplicates, and none that collide with the key or the point count.
pub fn check_output_names(spec: &JoinSpec<'_>) -> Result<(), QueryError> {
    let mut seen = vec![spec.key.to_string(), POINT_COUNT.to_string()];
    for a in spec.aggregates {
        let name = aggregate_name(a);
        if seen.contains(&name) {
            return Err(QueryError::rejected(format!(
                "The output column {name} is used twice; drop one aggregate or rename the column."
            )));
        }
        seen.push(name);
    }
    Ok(())
}

/// Common prefix: `pts` (one row per point, numbered), `hits` (one row per point that lies in an
/// area, with the lowest-coded area). A point on a shared edge or corner is in several areas but
/// keeps only the lowest code, so it is counted once.
fn with_clause(spec: &JoinSpec<'_>) -> String {
    let value_cols: String = spec
        .aggregates
        .iter()
        .enumerate()
        .map(|(i, a)| format!(", {} AS _v{i}", quote(&a.column)))
        .collect();
    let hit_cols: String = (0..spec.aggregates.len())
        .map(|i| format!(", p._v{i}"))
        .collect();
    format!(
        "WITH pts AS (\
            SELECT row_number() OVER () AS _pid, {geom} AS _geom{value_cols} FROM {points}\
         ), hits AS (\
            SELECT _pid, _code{hit_names} FROM (\
                SELECT p._pid, b.code AS _code{hit_cols}, \
                    row_number() OVER (PARTITION BY p._pid ORDER BY b.code) AS _rn \
                FROM pts p JOIN {boundary} b ON ST_Distance(b.geometry, p._geom) < {tol}\
            ) WHERE _rn = 1\
         )",
        geom = quote(spec.point_geom),
        points = spec.points,
        boundary = spec.boundary,
        tol = COVERS_TOLERANCE_SQL,
        hit_names = (0..spec.aggregates.len())
            .map(|i| format!(", _v{i}"))
            .collect::<String>(),
    )
}

/// The join: one row per area (every area, zero-point areas included), with its point count and
/// the aggregates. Ordered by the key. Output names are quoted.
pub fn spatial_join(spec: &JoinSpec<'_>) -> Result<Validated, QueryError> {
    check_output_names(spec)?;
    let aggs: String = spec
        .aggregates
        .iter()
        .enumerate()
        .map(|(i, a)| {
            format!(
                ", {} AS {}",
                a.func.sql(&format!("h._v{i}")),
                quote(&aggregate_name(a))
            )
        })
        .collect();
    let sql = format!(
        "{with} \
         SELECT b.code AS {key}, count(h._pid) AS {count}{aggs} \
         FROM {boundary} b LEFT JOIN hits h ON h._code = b.code \
         GROUP BY b.code ORDER BY b.code",
        with = with_clause(spec),
        key = quote(spec.key),
        count = quote(POINT_COUNT),
        boundary = spec.boundary,
    );
    validate(&sql)
}

/// Counts for the summary: points in total, points assigned to an area, and areas.
pub fn spatial_join_summary(spec: &JoinSpec<'_>) -> Result<Validated, QueryError> {
    let sql = format!(
        "{with} \
         SELECT (SELECT count(*) FROM pts) AS points_total, \
                (SELECT count(*) FROM hits) AS matched, \
                (SELECT count(DISTINCT _code) FROM hits) AS areas_with_points, \
                (SELECT count(*) FROM {boundary}) AS areas",
        with = with_clause(spec),
        boundary = spec.boundary,
    );
    validate(&sql)
}

/// The distinct geometry types of the points that have a geometry, for the points check.
pub fn point_types(points: &str, point_geom: &str) -> Result<Validated, QueryError> {
    validate(&format!(
        "SELECT DISTINCT CAST(ST_GeometryType({geom}) AS VARCHAR) AS geometry_type FROM {points} WHERE {geom} IS NOT NULL",
        geom = quote(point_geom),
    ))
}

/// `SELECT * FROM view LIMIT 0`: a view's columns and geometry, read without rows.
pub fn columns_sql(view: &str) -> Result<Validated, QueryError> {
    validate(&format!("SELECT * FROM {view} LIMIT 0"))
}
