//! Rule 2: geo-server never computes projections. Hosts compute them; geo-server validates and
//! registers. This test fails if Rust source or a Cargo manifest under `server/` names a
//! projection method. Matching is on whole words, so `forecasting_notes` is not a hit but
//! `forecast_model` is. A legitimate identifier that matches must be renamed; do not add an
//! allowlist.

use std::fs;
use std::path::{Path, PathBuf};

/// Lower-case terms that mark projection method code.
const FORBIDDEN: [&str; 5] = [
    "forecast",
    "arima",
    "run_projection",
    "projection_method",
    "prophet",
];

/// Every (term, byte offset) whole-word hit in `line`. A word boundary is any byte that is not
/// an ASCII letter or digit, so an underscore counts as a boundary.
fn hits_in_line(line: &str) -> Vec<&'static str> {
    let lower = line.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut found = Vec::new();
    for term in FORBIDDEN {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(term) {
            let start = from + pos;
            let end = start + term.len();
            let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
            let after_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
            if before_ok && after_ok {
                found.push(term);
            }
            from = end;
        }
    }
    found
}

fn is_scanned(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name == "Cargo.toml" || (path.extension().and_then(|e| e.to_str()) == Some("rs"))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if matches!(name.as_ref(), "target" | ".venv" | "node_modules") {
                continue;
            }
            walk(&path, out);
        } else if is_scanned(&path) && name != "no_projection_methods.rs" {
            out.push(path);
        }
    }
}

#[test]
fn server_has_no_projection_method_code() {
    let server = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let server = server.canonicalize().expect("server/ exists");
    let mut files = Vec::new();
    walk(&server, &mut files);
    assert!(
        !files.is_empty(),
        "the scan found no files under {}",
        server.display()
    );

    let mut report = Vec::new();
    for file in &files {
        let Ok(text) = fs::read_to_string(file) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            for term in hits_in_line(line) {
                let rel = file.strip_prefix(&server).unwrap_or(file);
                report.push(format!("server/{}:{}: {term}", rel.display(), i + 1));
            }
        }
    }
    assert!(
        report.is_empty(),
        "projection method names found under server/ (rule 2: geo-server never computes projections):\n{}",
        report.join("\n")
    );
}

#[test]
fn the_matcher_flags_known_bad_input() {
    assert_eq!(hits_in_line("let model = forecast(&series);"), ["forecast"]);
    assert_eq!(
        hits_in_line("fn run_projection(req: Req) {}"),
        ["run_projection"]
    );
    assert!(
        hits_in_line("use prophet::Prophet;")
            .iter()
            .all(|t| *t == "prophet")
    );
    assert_eq!(hits_in_line("ARIMA(1, 0, 1)"), ["arima"]);
    assert_eq!(
        hits_in_line("struct projection_method;"),
        ["projection_method"]
    );
    assert_eq!(hits_in_line("forecast_model"), ["forecast"]);
}

#[test]
fn the_matcher_ignores_words_that_only_contain_a_term() {
    assert!(hits_in_line("let forecasting_notes = 1;").is_empty());
    assert!(hits_in_line("let arimas = 2;").is_empty());
    assert!(hits_in_line("prophetic").is_empty());
    assert!(hits_in_line("projection_methods_list").is_empty());
}
