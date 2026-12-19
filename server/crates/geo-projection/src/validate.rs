//! Rules that need the whole file: interval order, both-or-neither intervals, one period form,
//! observed and projected rows present, and every `feature_id` in the geometry_ref dataset.

use std::collections::{BTreeSet, HashSet};

use serde::Serialize;

use crate::contract::{COLUMNS, idx};
use crate::table::{Cell, Period, Table};
use crate::{Problems, Violation};

/// How many unmatched feature IDs an error names.
pub const UNMATCHED_SHOWN: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ColumnInfo {
    pub name: &'static str,
    #[serde(rename = "type")]
    pub ty: &'static str,
    /// The request's unit, on `value`, `low` and `high` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// What a successful registration reports back.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    pub row_count: usize,
    pub periods: Vec<String>,
    pub scenarios: Vec<String>,
    /// Share of rows where `low` and `high` are both set, from 0 to 1.
    pub share_with_intervals: f64,
    pub columns: Vec<ColumnInfo>,
}

/// Check the whole table. `known_feature_ids` are the join keys of the geometry_ref dataset.
impl Summary {
    /// Set the unit on the value columns, the only ones a unit applies to.
    pub fn set_units(&mut self, units: &str) {
        for c in &mut self.columns {
            if matches!(c.name, "value" | "low" | "high") {
                c.unit = Some(units.to_string());
            }
        }
    }
}

pub fn validate(
    table: &Table,
    known_feature_ids: &HashSet<String>,
) -> Result<Summary, Vec<Violation>> {
    if table.is_empty() {
        return Err(vec![Violation::new("the file has no data rows")]);
    }
    let mut problems = Problems::default();
    let mut period_forms = BTreeSet::new();
    let mut observed = 0usize;
    let mut projected = 0usize;
    let mut with_interval = 0usize;
    let mut unmatched_rows = 0usize;
    let mut unmatched = Vec::new();

    for (i, row) in table.rows.iter().enumerate() {
        let row_no = i + 1;
        if let Cell::Period(p) = &row[idx::PERIOD] {
            period_forms.insert(matches!(p, Period::Date(_)));
        }
        match (&row[idx::VALUE], &row[idx::LOW], &row[idx::HIGH]) {
            (Cell::Number(_), Cell::Null, Cell::Null) => {}
            (Cell::Number(value), Cell::Number(low), Cell::Number(high)) => {
                with_interval += 1;
                if low > value {
                    problems.push(format!("row {row_no}: low must be <= value"));
                }
                if value > high {
                    problems.push(format!("row {row_no}: value must be <= high"));
                }
            }
            (Cell::Number(_), _, _) => {
                problems.push(format!(
                    "row {row_no}: low and high must both be set or both empty"
                ));
            }
            _ => problems.push(format!("row {row_no}: value is empty")),
        }
        match &row[idx::IS_PROJECTED] {
            Cell::Bool(true) => projected += 1,
            Cell::Bool(false) => observed += 1,
            _ => {}
        }
        if let Cell::Text(id) = &row[idx::FEATURE_ID]
            && !known_feature_ids.contains(id)
        {
            unmatched_rows += 1;
            if unmatched.len() < UNMATCHED_SHOWN && !unmatched.contains(id) {
                unmatched.push(id.clone());
            }
        }
    }

    if period_forms.len() > 1 {
        problems.push("period mixes dates and years; use one form per file");
    }
    if observed == 0 {
        problems.push("no observed rows (is_projected = false); a projection needs at least one observed period");
    }
    if projected == 0 {
        problems.push("no projected rows (is_projected = true); a projection needs at least one projected period");
    }
    if unmatched_rows > 0 {
        problems.push(format!(
            "{unmatched_rows} rows have a feature_id that is not in the geometry_ref dataset; first {} unmatched IDs: {}",
            UNMATCHED_SHOWN,
            unmatched.join(", ")
        ));
    }
    if !problems.is_empty() {
        return Err(problems.into_vec());
    }

    let periods: BTreeSet<Period> = table
        .rows
        .iter()
        .filter_map(|row| match &row[idx::PERIOD] {
            Cell::Period(p) => Some(p.clone()),
            _ => None,
        })
        .collect();
    let scenarios: BTreeSet<String> = table
        .rows
        .iter()
        .filter_map(|row| match &row[idx::SCENARIO] {
            Cell::Text(s) => Some(s.clone()),
            _ => None,
        })
        .collect();
    let row_count = table.rows.len();
    Ok(Summary {
        row_count,
        periods: periods.iter().map(Period::label).collect(),
        scenarios: scenarios.into_iter().collect(),
        share_with_intervals: with_interval as f64 / row_count as f64,
        columns: COLUMNS
            .iter()
            .map(|c| ColumnInfo {
                name: c.name,
                ty: c.kind.type_name(),
                unit: None,
            })
            .collect(),
    })
}
