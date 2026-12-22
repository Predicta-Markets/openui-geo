//! Reading the distinct values of a source column, behind one trait (`ColumnSource`).
//!
//! The real implementation runs one server-built query through `query::run_guarded`, the same
//! guarded path `/v1/query` uses: validation, dataset access, the row cap and the timeout all apply.
//! Nothing else in OUG-29 runs SQL. Tests use a fake that returns fixture values.

use async_trait::async_trait;
use geo_query::arrow::to_json_rows;
use geo_registry::Dataset;
use geo_registry::geomatch::matcher::ValueCount;
use serde_json::Value;

use crate::app::AppState;
use crate::error::ApiError;
use crate::query::{QueryOutcome, QueryRequest, run_guarded, to_api};

/// The distinct values of one column, with their row counts.
#[async_trait]
pub trait ColumnSource: Send + Sync {
    /// The distinct values of `column` in `dataset`. `None` when there are more than `limit`
    /// distinct values: the caller reports that as an error, never as a partial list.
    async fn distinct_values(
        &self,
        host: &str,
        dataset: &Dataset,
        column: &str,
        limit: u32,
    ) -> Result<Option<Vec<ValueCount>>, ApiError>;
}

/// Double-quote an identifier, doubling any embedded quote.
pub fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// The column must be one of the dataset's declared columns. Checked before anything is quoted.
pub fn check_column(dataset: &Dataset, column: &str) -> Result<(), ApiError> {
    let declared = dataset
        .schema
        .get("columns")
        .and_then(Value::as_array)
        .is_some_and(|cols| {
            cols.iter()
                .any(|c| c.get("name").and_then(Value::as_str) == Some(column))
        });
    if declared {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!(
            "{column:?} is not a column of dataset {}.",
            dataset.id
        )))
    }
}

/// The distinct-values query for a checked column and a registered dataset ID.
pub fn distinct_sql(dataset_id: &str, column: &str) -> String {
    format!(
        "SELECT CAST({col} AS VARCHAR) AS value, COUNT(*) AS row_count FROM {tbl} GROUP BY 1 ORDER BY 1",
        col = quote_ident(column),
        tbl = quote_ident(dataset_id),
    )
}

fn parse_row(row: &Value) -> ValueCount {
    ValueCount {
        value: row.get("value").and_then(Value::as_str).map(str::to_string),
        row_count: row.get("row_count").and_then(Value::as_i64).unwrap_or(0),
    }
}

/// The guarded implementation: one server-built `SELECT ... GROUP BY` through `run_guarded`.
pub struct GuardedColumnSource<'a> {
    pub state: &'a AppState,
}

#[async_trait]
impl ColumnSource for GuardedColumnSource<'_> {
    async fn distinct_values(
        &self,
        host: &str,
        dataset: &Dataset,
        column: &str,
        limit: u32,
    ) -> Result<Option<Vec<ValueCount>>, ApiError> {
        check_column(dataset, column)?;
        let req = QueryRequest {
            sql: distinct_sql(&dataset.id, column),
            datasets: Vec::new(),
            format: Some("json".into()),
            materialize: Some(false),
            geometry_ref: None,
        };
        match run_guarded(self.state, host, &req, limit).await? {
            QueryOutcome::Rows(out) => {
                let timeout = self.state.config.query_timeout_ms;
                let rows = to_json_rows(&out.schema, &out.batches)
                    .map_err(|e| to_api(e, limit, timeout))?;
                Ok(Some(rows.iter().map(parse_row).collect()))
            }
            QueryOutcome::OverLimit => Ok(None),
            QueryOutcome::Derived(_) => Err(ApiError::internal()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use geo_registry::{Kind, Source};
    use serde_json::json;

    fn dataset() -> Dataset {
        Dataset {
            id: "ds_wards".into(),
            kind: Kind::Vector,
            source: Source::Duckdb,
            name: "Wards".into(),
            location: "/data/wards.geoparquet".into(),
            geometry_ref: None,
            crs_source: None,
            schema: json!({"columns": [{"name": "ward_name", "type": "string"}]}),
            provenance: json!({}),
            owner_host: "levdex".into(),
            expires_at: None,
            pinned: false,
            managed: false,
            row_count: None,
            extent: None,
            stats: None,
            tiles_path: None,
            connection: None,
            max_age: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn a_declared_column_passes_and_anything_else_is_a_400() {
        assert!(check_column(&dataset(), "ward_name").is_ok());
        let err = check_column(&dataset(), "x\"; DROP TABLE datasets; --").unwrap_err();
        assert_eq!(err.status, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn identifiers_are_quoted_with_embedded_quotes_doubled() {
        assert_eq!(quote_ident("ward_name"), "\"ward_name\"");
        assert_eq!(quote_ident("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn the_distinct_query_groups_by_the_cast_value() {
        assert_eq!(
            distinct_sql("ds_wards", "ward_name"),
            "SELECT CAST(\"ward_name\" AS VARCHAR) AS value, COUNT(*) AS row_count FROM \"ds_wards\" GROUP BY 1 ORDER BY 1"
        );
    }

    #[test]
    fn rows_parse_with_a_blank_value_as_none() {
        let v = parse_row(&json!({"value": null, "row_count": 4}));
        assert_eq!(
            v,
            ValueCount {
                value: None,
                row_count: 4
            }
        );
        let v = parse_row(&json!({"value": "Westlands", "row_count": 9}));
        assert_eq!(
            v,
            ValueCount {
                value: Some("Westlands".into()),
                row_count: 9
            }
        );
    }
}
