//! The cost guard: the planner's estimate of how many rows a query reads or produces.
//!
//! Each engine plans the query with `EXPLAIN` (no `ANALYZE`, so nothing runs) and reports an
//! estimate per plan node. The largest estimate is compared with `max_estimated_rows`. An estimate
//! that cannot be read is `None`, and the caller lets the query run: the statement timeout is the
//! backstop. Estimates are approximate, so the limit is a guard against runaway joins, not a quota.

use serde_json::Value;

use crate::error::QueryError;

/// The largest numeric value under `key` anywhere in a JSON plan tree. Engines write estimates as
/// numbers or as strings, so both are read.
pub fn largest(plan: &Value, key: &str) -> Option<u64> {
    fn walk(v: &Value, key: &str, best: &mut Option<u64>) {
        match v {
            Value::Object(map) => {
                for (k, child) in map {
                    if k == key {
                        if let Some(n) = number(child) {
                            *best = Some(best.map_or(n, |b| b.max(n)));
                        }
                    }
                    walk(child, key, best);
                }
            }
            Value::Array(items) => items.iter().for_each(|c| walk(c, key, best)),
            _ => {}
        }
    }
    let mut best = None;
    walk(plan, key, &mut best);
    best
}

fn number(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0) as u64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f.max(0.0) as u64),
        _ => None,
    }
}

/// Reject when the estimate is known and above the limit. An unknown estimate passes.
pub fn check(estimate: Option<u64>, max_estimated_rows: u64) -> Result<(), QueryError> {
    match estimate {
        Some(n) if n > max_estimated_rows => Err(QueryError::EstimateTooLarge(max_estimated_rows)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn largest_reads_numbers_and_strings_at_every_depth() {
        let plan = json!([{ "Plan": { "Plan Rows": 5, "Plans": [
            { "Plan Rows": "120", "Plans": [{ "Plan Rows": 7.0 }] }
        ] } }]);
        assert_eq!(largest(&plan, "Plan Rows"), Some(120));
        assert_eq!(largest(&plan, "Estimated Cardinality"), None);
    }

    #[test]
    fn unknown_estimates_pass_and_known_ones_are_compared() {
        assert!(check(None, 10).is_ok());
        assert!(check(Some(10), 10).is_ok());
        assert!(matches!(
            check(Some(11), 10),
            Err(QueryError::EstimateTooLarge(10))
        ));
    }
}
