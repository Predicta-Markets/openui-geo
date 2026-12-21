//! The eval's prompt snapshots. `testdata/llm/eval-fragment.txt` and `testdata/llm/eval-tools-openai.json`
//! are what `eval/` counts tokens from, so they must stay equal to what geo-server builds. A change
//! to the fragment or the tool definitions fails here until the snapshot is refreshed on purpose:
//!
//!     GEO_UPDATE_EVAL_SNAPSHOTS=1 cargo test -p geo-llm --test eval_snapshot
//!
//! then commit the changed files and re-run `pnpm -C eval run replay --check`.

use std::fs;
use std::path::PathBuf;

use geo_llm::prompt::fragment;
use geo_llm::tools::{Format, render};

fn repo_file(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(rel)
}

fn eval_components() -> Vec<String> {
    let text = fs::read_to_string(repo_file("testdata/llm/eval-components.txt"))
        .expect("testdata/llm/eval-components.txt exists");
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

fn eval_fragment() -> String {
    fragment(&eval_components()).expect("every eval component is in the contract")
}

/// The reference fragment the 2000-character budget is set on (`budget.rs`). The eval reports its size.
fn reference_fragment() -> String {
    fragment(&["GeoMap", "VectorLayer", "MapLegend"])
        .expect("the reference components are in the contract")
}

fn eval_tools_json() -> String {
    let mut text =
        serde_json::to_string_pretty(&render(Format::OpenAi)).expect("tool definitions serialise");
    text.push('\n');
    text
}

/// Compares `fresh` with the committed file, or rewrites the file when the update variable is set.
fn check_snapshot(rel: &str, fresh: &str) {
    let path = repo_file(rel);
    if std::env::var_os("GEO_UPDATE_EVAL_SNAPSHOTS").is_some() {
        fs::write(&path, fresh).expect("snapshot is writable");
        return;
    }
    let committed = fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == fresh,
        "{rel} no longer matches what geo-server builds. Refresh it with \
         GEO_UPDATE_EVAL_SNAPSHOTS=1 cargo test -p geo-llm --test eval_snapshot, then commit it."
    );
}

#[test]
fn the_eval_fragment_matches_its_snapshot() {
    check_snapshot("testdata/llm/eval-fragment.txt", &eval_fragment());
}

#[test]
fn the_reference_fragment_matches_its_snapshot() {
    check_snapshot("testdata/llm/reference-fragment.txt", &reference_fragment());
}

#[test]
fn the_eval_tool_definitions_match_their_snapshot() {
    check_snapshot("testdata/llm/eval-tools-openai.json", &eval_tools_json());
}
