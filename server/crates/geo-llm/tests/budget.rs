//! The size budget for the prompt fragment. The GeoMap + VectorLayer + MapLegend fragment is the
//! reference case. It measured 1440 characters, 351 tokens (o200k_base) and 353 tokens
//! (cl100k_base), recorded in docs/llm-surface.md. The budget is characters: a tokenizer is not a
//! dependency of this crate.

use geo_llm::prompt::fragment;

/// Characters allowed for the reference fragment. About 500 tokens at 4 characters per token.
pub const BUDGET_CHARS: usize = 2000;

#[test]
fn the_reference_fragment_fits_the_budget() {
    let text = fragment(&["GeoMap", "VectorLayer", "MapLegend"]).unwrap();
    let chars = text.chars().count();
    assert!(
        chars <= BUDGET_CHARS,
        "the GeoMap + VectorLayer + MapLegend fragment is {chars} characters, over the {BUDGET_CHARS} budget"
    );
}

#[test]
fn the_reference_fragment_is_not_trivially_small() {
    // A guard against an empty or truncated fragment passing the budget.
    let text = fragment(&["GeoMap", "VectorLayer", "MapLegend"]).unwrap();
    assert!(text.chars().count() > 1000);
}
