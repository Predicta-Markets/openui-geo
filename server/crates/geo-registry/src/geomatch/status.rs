//! The match status model. The only place its rules are written.
//!
//! Every distinct source value has exactly one status:
//! - `auto`: exact match on a normalised name or alt name, one code. In the join.
//! - `suggested`: a fuzzy best candidate, or an exact tie. Not in the join until accepted.
//! - `accepted`: a suggestion the user accepted, one by one or by "accept all above". In the join.
//! - `chosen`: a code the user picked from the boundary. In the join.
//! - `left_out`: the user removed the value from the map. Not in the join.
//! - `unmatched`: no candidate in this geography. Not in the join.

/// The confidence at or above which a suggestion is shown as high (green) and may be accepted in bulk.
pub const ACCEPT_ALL_THRESHOLD: f64 = 0.8;
/// The lowest fuzzy score that is still a suggestion. Below it the value is unmatched. Measured:
/// unrelated names score up to about 0.66 ("Kisumu Town" against "Embakasi North"), messy real
/// names 0.92 to 0.98, so 0.7 keeps out-of-scope names out while the 0.5 to 0.8 band stays usable.
pub const SUGGEST_AT_LEAST: f64 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Auto,
    Suggested,
    Accepted,
    Chosen,
    LeftOut,
    Unmatched,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Auto => "auto",
            Status::Suggested => "suggested",
            Status::Accepted => "accepted",
            Status::Chosen => "chosen",
            Status::LeftOut => "left_out",
            Status::Unmatched => "unmatched",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "auto" => Status::Auto,
            "suggested" => Status::Suggested,
            "accepted" => Status::Accepted,
            "chosen" => Status::Chosen,
            "left_out" => Status::LeftOut,
            "unmatched" => Status::Unmatched,
            _ => return None,
        })
    }

    /// True when the value's rows are in the join dataset (`geo_data`).
    pub fn in_join(self) -> bool {
        matches!(self, Status::Auto | Status::Accepted | Status::Chosen)
    }

    /// True when the value's rows count in the header as "didn't match".
    pub fn didnt_match(self) -> bool {
        matches!(self, Status::Suggested | Status::Unmatched)
    }
}

/// True when the top two candidates have the same score: the match is a tie and never bulk-accepted.
pub fn is_tied(top_scores: &[f64]) -> bool {
    matches!(top_scores, [a, b, ..] if a == b)
}

/// "Accept all above": only a suggestion, not tied, at or above the threshold.
pub fn accept_all_eligible(
    status: Status,
    confidence: Option<f64>,
    tied: bool,
    threshold: f64,
) -> bool {
    status == Status::Suggested && !tied && confidence.is_some_and(|c| c >= threshold)
}

/// The header counts: `(rows that did not match, all rows)`, from `(row_count, status)` pairs.
pub fn header_counts(rows: &[(i64, Status)]) -> (i64, i64) {
    let total = rows.iter().map(|(n, _)| n).sum();
    let unmatched = rows
        .iter()
        .filter(|(_, s)| s.didnt_match())
        .map(|(n, _)| n)
        .sum();
    (unmatched, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips() {
        for s in [
            Status::Auto,
            Status::Suggested,
            Status::Accepted,
            Status::Chosen,
            Status::LeftOut,
            Status::Unmatched,
        ] {
            assert_eq!(Status::parse(s.as_str()), Some(s));
        }
        assert_eq!(Status::parse("guessed"), None);
    }

    #[test]
    fn only_auto_accepted_and_chosen_are_in_the_join() {
        assert!(Status::Auto.in_join());
        assert!(Status::Accepted.in_join());
        assert!(Status::Chosen.in_join());
        assert!(!Status::Suggested.in_join());
        assert!(!Status::LeftOut.in_join());
        assert!(!Status::Unmatched.in_join());
    }

    #[test]
    fn ties_are_detected_from_the_top_two_scores() {
        assert!(is_tied(&[1.0, 1.0]));
        assert!(!is_tied(&[0.91, 0.82]));
        assert!(!is_tied(&[0.91]));
    }

    #[test]
    fn accept_all_takes_only_untied_suggestions_at_threshold() {
        let t = ACCEPT_ALL_THRESHOLD;
        assert!(accept_all_eligible(Status::Suggested, Some(0.82), false, t));
        assert!(accept_all_eligible(Status::Suggested, Some(0.8), false, t));
        assert!(!accept_all_eligible(
            Status::Suggested,
            Some(0.79),
            false,
            t
        ));
        assert!(!accept_all_eligible(Status::Suggested, Some(0.95), true, t));
        assert!(!accept_all_eligible(Status::Unmatched, None, false, t));
        assert!(!accept_all_eligible(Status::Auto, Some(1.0), false, t));
    }

    #[test]
    fn header_counts_unmatched_and_suggested_against_all_rows() {
        let rows = [
            (1000, Status::Auto),
            (400, Status::Suggested),
            (50, Status::Unmatched),
            (12, Status::Accepted),
        ];
        assert_eq!(header_counts(&rows), (450, 1462));
    }
}
