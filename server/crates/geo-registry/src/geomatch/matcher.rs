//! Matches distinct source values to boundary codes. Pure: no database, no request data.
//!
//! Per value: exact match on a normalised name, alt name or the boundary's own code (one code is
//! `auto`; several codes are a tie, `suggested`). A column that already holds the boundary's codes
//! therefore matches itself. Codes take no part in the fuzzy score, so a misspelt name is never
//! suggested a code. Otherwise the best Jaro-Winkler score over the names and alt names
//! (`suggested` at or above `SUGGEST_AT_LEAST`, with the top three candidates; else `unmatched`).

use crate::boundary::BoundaryName;
use crate::geomatch::normalise::normalise;
use crate::geomatch::status::{SUGGEST_AT_LEAST, Status};

/// How many candidates a row carries.
pub const CANDIDATES: usize = 3;

/// One distinct value of the source column and how many rows hold it. `None` is a blank value.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueCount {
    pub value: Option<String>,
    pub row_count: i64,
}

/// A possible code for a value, with its score in [0, 1].
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub code: String,
    pub name: Option<String>,
    pub score: f64,
}

/// The match result for one distinct value. `value` is the source cell as it is (not trimmed);
/// a NULL cell is `""`, listed together with empty cells.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchRow {
    pub value: String,
    pub row_count: i64,
    pub status: Status,
    pub code: Option<String>,
    pub confidence: Option<f64>,
    pub candidates: Vec<Candidate>,
}

/// Jaro-Winkler similarity of two strings, in [0, 1].
pub fn jaro_winkler(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let window = (a.len().max(b.len()) / 2).saturating_sub(1);
    let mut a_hit = vec![false; a.len()];
    let mut b_hit = vec![false; b.len()];
    let mut matches = 0usize;
    for i in 0..a.len() {
        let lo = i.saturating_sub(window);
        let hi = (i + window + 1).min(b.len());
        for j in lo..hi {
            if !b_hit[j] && a[i] == b[j] {
                a_hit[i] = true;
                b_hit[j] = true;
                matches += 1;
                break;
            }
        }
    }
    if matches == 0 {
        return 0.0;
    }
    let mut transpositions = 0usize;
    let mut k = 0usize;
    for i in 0..a.len() {
        if a_hit[i] {
            while !b_hit[k] {
                k += 1;
            }
            if a[i] != b[k] {
                transpositions += 1;
            }
            k += 1;
        }
    }
    let m = matches as f64;
    let t = transpositions as f64 / 2.0;
    let jaro = (m / a.len() as f64 + m / b.len() as f64 + (m - t) / m) / 3.0;
    if jaro <= 0.7 {
        return jaro;
    }
    let prefix = a
        .iter()
        .zip(b.iter())
        .take(4)
        .take_while(|(x, y)| x == y)
        .count() as f64;
    jaro + prefix * 0.1 * (1.0 - jaro)
}

/// Two decimals, the precision a confidence is shown and compared at.
fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// A name that a value may match: the normalised name and each normalised alt name.
struct Forms {
    code: String,
    /// The boundary's own code in matching form; it matches exactly, never fuzzily.
    code_form: String,
    name: Option<String>,
    forms: Vec<String>,
}

fn blank_row(row_count: i64) -> MatchRow {
    MatchRow {
        value: String::new(),
        row_count,
        status: Status::Unmatched,
        code: None,
        confidence: None,
        candidates: Vec::new(),
    }
}

/// Match each distinct value. `parent_scope`, when set, keeps only the names whose `parent_code`
/// is that code. Output is in the order of `values`.
pub fn match_values(
    values: &[ValueCount],
    names: &[BoundaryName],
    parent_scope: Option<&str>,
) -> Vec<MatchRow> {
    let scoped: Vec<Forms> = names
        .iter()
        .filter(|n| parent_scope.is_none_or(|p| n.parent_code.as_deref() == Some(p)))
        .map(|n| {
            let mut forms = Vec::with_capacity(1 + n.alt_names.len());
            if let Some(name) = &n.name {
                forms.push(normalise(name));
            }
            forms.extend(n.alt_names.iter().map(|a| normalise(a)));
            forms.retain(|f| !f.is_empty());
            Forms {
                code: n.code.clone(),
                code_form: normalise(&n.code),
                name: n.name.clone(),
                forms,
            }
        })
        .collect();

    // A row's key is the source cell as it is (untrimmed), so the join table's value equals the
    // cell a host joins on. A NULL cell and an empty cell are one blank row (`""`). Equal keys
    // are merged and their counts added, so each key is listed once and never collides.
    let mut keyed: Vec<(String, i64)> = Vec::with_capacity(values.len());
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for v in values {
        let key = v.value.clone().unwrap_or_default();
        match seen.get(&key) {
            Some(&i) => keyed[i].1 += v.row_count,
            None => {
                seen.insert(key.clone(), keyed.len());
                keyed.push((key, v.row_count));
            }
        }
    }

    keyed
        .into_iter()
        .map(|(key, row_count)| {
            if key.trim().is_empty() {
                MatchRow {
                    value: key,
                    ..blank_row(row_count)
                }
            } else {
                let mut row = match_one(key.trim(), row_count, &scoped);
                row.value = key;
                row
            }
        })
        .collect()
}

fn match_one(raw: &str, row_count: i64, names: &[Forms]) -> MatchRow {
    let norm = normalise(raw);
    if norm.is_empty() {
        return MatchRow {
            value: raw.to_string(),
            ..blank_row(row_count)
        };
    }

    // Exact: a normalised name or alt name is the same as the value.
    let mut exact: Vec<Candidate> = names
        .iter()
        .filter(|n| n.forms.contains(&norm) || n.code_form == norm)
        .map(|n| Candidate {
            code: n.code.clone(),
            name: n.name.clone(),
            score: 1.0,
        })
        .collect();
    if !exact.is_empty() {
        exact.sort_by(|a, b| a.code.cmp(&b.code));
        exact.truncate(CANDIDATES);
        let status = if exact.len() == 1 {
            Status::Auto
        } else {
            Status::Suggested
        };
        let code = exact[0].code.clone();
        return MatchRow {
            value: raw.to_string(),
            row_count,
            status,
            code: Some(code),
            confidence: Some(1.0),
            candidates: exact,
        };
    }

    // Fuzzy: the best score over each name's forms.
    let mut scored: Vec<Candidate> = names
        .iter()
        .filter_map(|n| {
            let best = n
                .forms
                .iter()
                .map(|f| jaro_winkler(&norm, f))
                .fold(0.0_f64, f64::max);
            (best >= SUGGEST_AT_LEAST).then(|| Candidate {
                code: n.code.clone(),
                name: n.name.clone(),
                score: round2(best),
            })
        })
        .collect();
    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.code.cmp(&b.code))
    });
    scored.truncate(CANDIDATES);
    if scored.is_empty() {
        return MatchRow {
            value: raw.to_string(),
            ..blank_row(row_count)
        };
    }
    let best = scored[0].clone();
    MatchRow {
        value: raw.to_string(),
        row_count,
        status: Status::Suggested,
        code: Some(best.code.clone()),
        confidence: Some(best.score),
        candidates: scored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(code: &str, name: &str, parent: Option<&str>, alts: &[&str]) -> BoundaryName {
        BoundaryName {
            code: code.into(),
            name: Some(name.into()),
            parent_code: parent.map(str::to_string),
            alt_names: alts.iter().map(|a| a.to_string()).collect(),
        }
    }

    fn wards() -> Vec<BoundaryName> {
        vec![
            name(
                "KE047001",
                "Nairobi Central",
                Some("KE047A"),
                &["Nairobi CBD"],
            ),
            name("KE047002", "Embakasi North", Some("KE047B"), &[]),
            name("KE047003", "Lang'ata", Some("KE047B"), &["Langata Road"]),
            name("KE047004", "Kawangware", Some("KE047A"), &[]),
            name("KE047005", "Westlands", Some("KE047A"), &[]),
        ]
    }

    fn values(vs: &[&str]) -> Vec<ValueCount> {
        vs.iter()
            .enumerate()
            .map(|(i, v)| ValueCount {
                value: Some(v.to_string()),
                row_count: (i as i64 + 1) * 10,
            })
            .collect()
    }

    fn one(v: &str) -> MatchRow {
        match_values(&values(&[v]), &wards(), None).remove(0)
    }

    #[test]
    fn jaro_winkler_matches_known_values() {
        assert!((jaro_winkler("martha", "marhta") - 0.961).abs() < 0.001);
        assert!((jaro_winkler("abc", "abc") - 1.0).abs() < 1e-12);
        assert_eq!(jaro_winkler("abc", "xyz"), 0.0);
    }

    #[test]
    fn a_value_that_is_a_boundary_code_matches_it_exactly() {
        let r = one("KE047004");
        assert_eq!(r.status, Status::Auto);
        assert_eq!(r.code.as_deref(), Some("KE047004"));
        assert_eq!(r.confidence, Some(1.0));
        // Case and spacing do not matter, as for names.
        assert_eq!(one(" ke047004 ").code.as_deref(), Some("KE047004"));
    }

    #[test]
    fn codes_with_a_prefix_and_dash_match_themselves() {
        let names = vec![
            name("KEN-890", "Rift Valley", None, &[]),
            name("KEN-891", "Western", None, &[]),
        ];
        let rows = match_values(&values(&["KEN-890", "KEN-891"]), &names, None);
        assert_eq!(rows[0].code.as_deref(), Some("KEN-890"));
        assert_eq!(rows[1].code.as_deref(), Some("KEN-891"));
        assert!(rows.iter().all(|r| r.status == Status::Auto));
    }

    #[test]
    fn a_misspelt_code_is_not_suggested_a_code() {
        // Codes are exact only: "KE047009" is not near-matched to KE047001..5.
        let r = one("KE047009");
        assert_eq!(r.status, Status::Unmatched);
        assert_eq!(r.code, None);
    }

    #[test]
    fn exact_match_on_a_normalised_name_is_auto() {
        let r = one("EMBAKASI  NORTH");
        assert_eq!(r.status, Status::Auto);
        assert_eq!(r.code.as_deref(), Some("KE047002"));
        assert_eq!(r.confidence, Some(1.0));
    }

    #[test]
    fn exact_match_on_an_alt_name_is_auto() {
        let r = one("Nairobi CBD");
        assert_eq!(r.status, Status::Auto);
        assert_eq!(r.code.as_deref(), Some("KE047001"));
        let r = one("langata road");
        assert_eq!(r.code.as_deref(), Some("KE047003"));
    }

    #[test]
    fn a_messy_name_is_a_suggestion_with_its_best_candidate() {
        let r = one("Embakasi Nth");
        assert_eq!(r.status, Status::Suggested);
        assert_eq!(r.code.as_deref(), Some("KE047002"));
        let c = r.confidence.unwrap();
        assert!(c >= 0.8, "confidence {c}");
        assert_eq!(r.candidates[0].name.as_deref(), Some("Embakasi North"));
    }

    #[test]
    fn fuzzy_candidates_are_the_top_three_and_sorted() {
        let r = one("Kawangwar");
        assert_eq!(r.status, Status::Suggested);
        assert_eq!(r.code.as_deref(), Some("KE047004"));
        assert!(r.candidates.len() <= CANDIDATES);
        let scores: Vec<f64> = r.candidates.iter().map(|c| c.score).collect();
        assert!(scores.windows(2).all(|w| w[0] >= w[1]));
    }

    #[test]
    fn out_of_scope_names_are_unmatched_not_guessed() {
        let r = one("Kisumu Town");
        assert_eq!(r.status, Status::Unmatched);
        assert_eq!(r.code, None);
        assert_eq!(r.confidence, None);
        assert!(r.candidates.is_empty());
        assert_eq!(one("Mombasa Island").status, Status::Unmatched);
    }

    #[test]
    fn a_blank_value_is_unmatched_and_keeps_its_count() {
        let vs = vec![
            ValueCount {
                value: None,
                row_count: 7,
            },
            ValueCount {
                value: Some("   ".into()),
                row_count: 3,
            },
        ];
        let rows = match_values(&vs, &wards(), None);
        assert!(rows.iter().all(|r| r.status == Status::Unmatched));
        assert_eq!(rows[0].value, "");
        assert_eq!(rows[0].row_count, 7);
        assert_eq!(rows[1].value, "   ", "the cell is kept as it is");
        assert_eq!(rows[1].row_count, 3);
    }

    #[test]
    fn padded_null_and_empty_values_never_share_a_key() {
        let vs = vec![
            ValueCount {
                value: Some("Westlands".into()),
                row_count: 9,
            },
            ValueCount {
                value: Some("Westlands ".into()),
                row_count: 2,
            },
            ValueCount {
                value: None,
                row_count: 4,
            },
            ValueCount {
                value: Some(String::new()),
                row_count: 3,
            },
        ];
        let rows = match_values(&vs, &wards(), None);
        let keys: Vec<&str> = rows.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(keys, ["Westlands", "Westlands ", ""]);
        assert_eq!(rows[0].status, Status::Auto);
        assert_eq!(
            rows[1].status,
            Status::Auto,
            "padding is ignored for matching"
        );
        assert_eq!(rows[1].code.as_deref(), Some("KE047005"));
        assert_eq!(rows[2].status, Status::Unmatched);
        assert_eq!(
            rows[2].row_count, 7,
            "NULL and empty cells are one blank row"
        );
    }

    #[test]
    fn two_exact_names_are_a_tie_that_is_listed() {
        let names = vec![
            name("KE047010", "Central", Some("KE047A"), &[]),
            name("KE047011", "Central", Some("KE047B"), &[]),
        ];
        let r = match_values(&values(&["Central"]), &names, None).remove(0);
        assert_eq!(r.status, Status::Suggested);
        assert_eq!(r.candidates.len(), 2);
        assert_eq!(r.code.as_deref(), Some("KE047010"));
    }

    #[test]
    fn parent_scope_keeps_only_names_under_that_parent() {
        let r = match_values(&values(&["Embakasi North"]), &wards(), Some("KE047A")).remove(0);
        assert_eq!(r.status, Status::Unmatched);
        let r = match_values(&values(&["Westlands"]), &wards(), Some("KE047A")).remove(0);
        assert_eq!(r.status, Status::Auto);
        assert_eq!(r.code.as_deref(), Some("KE047005"));
    }

    #[test]
    fn output_keeps_the_order_of_the_input() {
        let rows = match_values(
            &values(&["Westlands", "Kisumu Town", "Kawangware"]),
            &wards(),
            None,
        );
        let order: Vec<&str> = rows.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(order, ["Westlands", "Kisumu Town", "Kawangware"]);
    }
}
