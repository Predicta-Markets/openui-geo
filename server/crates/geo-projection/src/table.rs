//! A validated file in memory: one row per contract row, cells in contract column order.

use serde_json::{Map, Value, json};

use crate::contract::{COLUMNS, ColumnKind, idx};

/// A `period` value. Dates sort before years; within a kind, order is chronological.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Period {
    /// An ISO date, `YYYY-MM-DD`.
    Date(String),
    /// A year (or any integer from a Parquet integer column).
    Year(i64),
}

impl Period {
    pub fn label(&self) -> String {
        match self {
            Period::Date(d) => d.clone(),
            Period::Year(y) => y.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// An empty optional cell (`low` or `high` without an interval).
    Null,
    Text(String),
    Period(Period),
    Number(f64),
    Bool(bool),
}

impl Cell {
    pub fn to_json(&self) -> Value {
        match self {
            Cell::Null => Value::Null,
            Cell::Text(s) => json!(s),
            Cell::Period(p) => match p {
                Period::Date(d) => json!(d),
                Period::Year(y) => json!(y),
            },
            Cell::Number(v) => json!(v),
            Cell::Bool(b) => json!(b),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub rows: Vec<Vec<Cell>>,
}

impl Table {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The first `n` rows as JSON objects keyed by column name.
    pub fn samples(&self, n: usize) -> Vec<Value> {
        self.rows
            .iter()
            .take(n)
            .map(|row| {
                let obj: Map<String, Value> = COLUMNS
                    .iter()
                    .zip(row)
                    .map(|(c, cell)| (c.name.to_string(), cell.to_json()))
                    .collect();
                Value::Object(obj)
            })
            .collect()
    }

    /// The table as a Parquet file with the contract's columns, so the query engine can read it.
    /// A year `period` is written as an integer and a date `period` as text (`YYYY-MM-DD`).
    pub fn to_parquet(&self) -> Result<Vec<u8>, String> {
        use std::sync::Arc;

        use arrow_array::{
            ArrayRef, BooleanArray, Float64Array, Int64Array, RecordBatch, StringArray,
        };
        use arrow_schema::{DataType, Field, Schema};
        use parquet::arrow::ArrowWriter;

        let years = self
            .rows
            .iter()
            .all(|r| matches!(r.get(idx::PERIOD), Some(Cell::Period(Period::Year(_)))));
        let text = |j: usize| -> ArrayRef {
            Arc::new(StringArray::from_iter(self.rows.iter().map(
                |r| match r.get(j) {
                    Some(Cell::Text(s)) => Some(s.clone()),
                    Some(Cell::Period(p)) => Some(p.label()),
                    _ => None,
                },
            )))
        };
        let number = |j: usize| -> ArrayRef {
            Arc::new(Float64Array::from_iter(self.rows.iter().map(
                |r| match r.get(j) {
                    Some(Cell::Number(v)) => Some(*v),
                    _ => None,
                },
            )))
        };
        let period: ArrayRef = if years {
            Arc::new(Int64Array::from_iter(self.rows.iter().map(
                |r| match r.get(idx::PERIOD) {
                    Some(Cell::Period(Period::Year(y))) => Some(*y),
                    _ => None,
                },
            )))
        } else {
            text(idx::PERIOD)
        };
        let projected: ArrayRef =
            Arc::new(BooleanArray::from_iter(self.rows.iter().map(
                |r| match r.get(idx::IS_PROJECTED) {
                    Some(Cell::Bool(b)) => Some(*b),
                    _ => None,
                },
            )));
        let schema = Arc::new(Schema::new(vec![
            Field::new("feature_id", DataType::Utf8, false),
            Field::new(
                "period",
                if years {
                    DataType::Int64
                } else {
                    DataType::Utf8
                },
                false,
            ),
            Field::new("scenario", DataType::Utf8, true),
            Field::new("value", DataType::Float64, true),
            Field::new("low", DataType::Float64, true),
            Field::new("high", DataType::Float64, true),
            Field::new("is_projected", DataType::Boolean, true),
            Field::new("method", DataType::Utf8, true),
        ]));
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![
                text(idx::FEATURE_ID),
                period,
                text(idx::SCENARIO),
                number(idx::VALUE),
                number(idx::LOW),
                number(idx::HIGH),
                projected,
                text(idx::METHOD),
            ],
        )
        .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        let mut writer = ArrowWriter::try_new(&mut out, schema, None).map_err(|e| e.to_string())?;
        writer.write(&batch).map_err(|e| e.to_string())?;
        writer.close().map_err(|e| e.to_string())?;
        Ok(out)
    }

    /// Min, max and mean of each numeric column that has at least one value.
    pub fn numeric_stats(&self) -> Value {
        let mut out = Map::new();
        for (j, col) in COLUMNS.iter().enumerate() {
            if col.kind != ColumnKind::Number {
                continue;
            }
            let values: Vec<f64> = self
                .rows
                .iter()
                .filter_map(|row| match row.get(j) {
                    Some(Cell::Number(v)) => Some(*v),
                    _ => None,
                })
                .collect();
            if values.is_empty() {
                continue;
            }
            let min = values.iter().copied().fold(f64::INFINITY, f64::min);
            let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let mean = values.iter().sum::<f64>() / values.len() as f64;
            out.insert(
                col.name.to_string(),
                json!({ "min": min, "max": max, "mean": mean }),
            );
        }
        Value::Object(out)
    }
}
