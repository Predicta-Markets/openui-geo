//! Tiered briefs built from values stored on the record. No dataset rows are read here.
//!
//! `short` is one line under 300 characters and never contains sample rows.
//! `full` adds the whole schema, up to 10 stored sample rows and numeric column statistics.

use serde::Serialize;
use serde_json::Value;

use crate::Dataset;

pub const SHORT_MAX_CHARS: usize = 300;
pub const MAX_SAMPLES: usize = 10;

const NUMERIC_TYPES: &[&str] = &[
    "integer", "int", "int2", "int4", "int8", "smallint", "bigint", "tinyint", "float", "float4",
    "float8", "double", "real", "decimal", "numeric", "number",
];

pub fn is_numeric_type(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    let base = t.split(['(', ' ']).next().unwrap_or("");
    NUMERIC_TYPES.contains(&base)
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut o: String = s.chars().take(max.saturating_sub(1)).collect();
        o.push('…');
        o
    }
}

fn schema_columns(d: &Dataset) -> Vec<&Value> {
    d.schema
        .get("columns")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

fn column_text(c: &Value) -> Option<String> {
    let name = c.get("name")?.as_str()?;
    let ty = c.get("type").and_then(Value::as_str).unwrap_or("");
    let unit = c
        .get("unit")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty());
    let mut s = cut(name, 24);
    match (ty.is_empty(), unit) {
        (true, None) => {}
        (true, Some(u)) => s.push_str(&format!(" ({})", cut(u, 12))),
        (false, None) => s.push_str(&format!(" ({})", cut(ty, 12))),
        (false, Some(u)) => s.push_str(&format!(" ({}, {})", cut(ty, 12), cut(u, 12))),
    }
    Some(s)
}

fn is_geometry(c: &Value) -> bool {
    c.get("type")
        .and_then(Value::as_str)
        .is_some_and(|t| t.eq_ignore_ascii_case("geometry"))
}

fn extent_text(e: &[f64]) -> String {
    let f = |v: f64| format!("{:.2}", v);
    format!("extent {}, {}, {}, {}", f(e[0]), f(e[1]), f(e[2]), f(e[3]))
}

/// One line, at most 300 characters. Fields that are not stored are left out.
pub fn short(d: &Dataset) -> String {
    let mut head = format!("{} ({})", cut(&d.name, 60), d.kind.as_str());
    if let Some(n) = d.row_count {
        head.push_str(&format!("; {n} rows"));
    }
    if let Some(e) = d.extent.as_deref().filter(|e| e.len() == 4) {
        head.push_str(&format!("; {}", extent_text(e)));
    }
    let cols: Vec<String> = schema_columns(d)
        .into_iter()
        .filter(|c| !is_geometry(c))
        .filter_map(column_text)
        .collect();
    if cols.is_empty() {
        return cut(&head, SHORT_MAX_CHARS);
    }
    let prefix = format!("{head}; columns: ");
    let mut out = prefix.clone();
    let mut shown = 0;
    for (i, c) in cols.iter().enumerate() {
        let remaining = cols.len() - i - 1;
        let sep = if shown == 0 { "" } else { ", " };
        // Leave room for a "+N more" tail when columns remain after this one.
        let tail = if remaining > 0 {
            format!(", +{remaining} more")
        } else {
            String::new()
        };
        let candidate_len =
            out.chars().count() + sep.len() + c.chars().count() + tail.chars().count();
        if candidate_len > SHORT_MAX_CHARS {
            break;
        }
        out.push_str(sep);
        out.push_str(c);
        shown += 1;
    }
    if shown == 0 {
        return cut(&head, SHORT_MAX_CHARS);
    }
    if shown < cols.len() {
        out.push_str(&format!(", +{} more", cols.len() - shown));
    }
    out
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FullBrief {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source: String,
    pub crs_source: Option<String>,
    pub row_count: Option<i64>,
    pub extent: Option<Vec<f64>>,
    pub schema: Value,
    /// Stored sample rows, at most 10. Empty when none were stored.
    pub samples: Vec<Value>,
    /// Min, max and mean per numeric column.
    pub stats: serde_json::Map<String, Value>,
}

pub fn full(d: &Dataset) -> FullBrief {
    let samples = d
        .stats
        .as_ref()
        .and_then(|s| s.get("samples"))
        .and_then(Value::as_array)
        .map(|a| a.iter().take(MAX_SAMPLES).cloned().collect())
        .unwrap_or_default();
    let stored = d
        .stats
        .as_ref()
        .and_then(|s| s.get("columns"))
        .and_then(Value::as_object);
    let mut stats = serde_json::Map::new();
    if let Some(stored) = stored {
        for c in schema_columns(d) {
            let (Some(name), Some(ty)) = (
                c.get("name").and_then(Value::as_str),
                c.get("type").and_then(Value::as_str),
            ) else {
                continue;
            };
            if is_numeric_type(ty)
                && let Some(v) = stored.get(name)
            {
                stats.insert(name.to_string(), v.clone());
            }
        }
    }
    FullBrief {
        id: d.id.clone(),
        name: d.name.clone(),
        kind: d.kind.as_str().into(),
        source: d.source.as_str().into(),
        crs_source: d.crs_source.clone(),
        row_count: d.row_count,
        extent: d.extent.clone(),
        schema: d.schema.clone(),
        samples,
        stats,
    }
}
