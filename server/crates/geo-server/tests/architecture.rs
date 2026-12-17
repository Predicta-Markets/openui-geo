//! Rule 3 (CLAUDE.md): request-derived SQL runs only through `geo-query`.
//!
//! A file scan of `server/crates/*`:
//! - A: nothing outside `crates/geo-query` uses DuckDB (source or Cargo.toml).
//! - B: a `sqlx::query*` call whose first argument is not a string literal or an UPPER_CASE const is
//!   allowed only in `crates/geo-query` and the allow-list below.
//! - C: `crates/geo-server/src` has no such call at all, so request strings cannot reach sqlx from handlers.

use std::path::{Path, PathBuf};

/// Files that build SQL with `format!` from fixed column lists or test harness values, never from a request.
/// Review this list in the PR that changes it.
const NON_LITERAL_SQLX_ALLOW: &[&str] = &[
    // Registry queries built from fixed column lists.
    "crates/geo-registry/src/lib.rs",
    "crates/geo-registry/src/boundary.rs",
    // Boundary ingest checks on a generated scratch table: fixed templates; the table name is
    // generated and the code, name and parent fields are checked against the file's columns
    // and quoted with `ident`. No SQL text comes from the request.
    "crates/geo-registry/src/boundary_ingest.rs",
    // PostGIS tile SQL: a fixed ST_AsMVT template; schema, table and column names come from the
    // registered dataset and the catalog, are validated and quoted, and tile coordinates are bound.
    "crates/geo-tiles/src/postgis.rs",
    // Test harnesses: CREATE/DROP DATABASE with a generated name.
    "crates/geo-registry/tests/common.rs",
    // Test harness: CREATE TABLE in the boundary scratch schema with a generated name.
    "crates/geo-registry/tests/boundary_ingest.rs",
    "crates/geo-server/tests/common/mod.rs",
    "crates/geo-server/tests/migrate.rs",
];

#[derive(Debug, PartialEq, Eq)]
struct Violation {
    rule: char,
    file: String,
    detail: String,
}

fn in_geo_query(rel: &str) -> bool {
    rel.starts_with("crates/geo-query/")
}

/// Calls to `sqlx::query*` / `sqlx::raw_sql` whose first argument is not a literal or a const.
fn non_literal_sqlx_calls(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = src.as_bytes();
    let mut from = 0;
    while let Some(i) = src[from..].find("sqlx::") {
        let start = from + i + "sqlx::".len();
        from = start;
        let rest = &src[start..];
        let name_len = rest
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
            .count();
        let name = &rest[..name_len];
        if !(name.starts_with("query") || name == "raw_sql") {
            continue;
        }
        let mut j = start + name_len;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if src[j..].starts_with("::<") {
            let mut depth = 0;
            while j < b.len() {
                match b[j] {
                    b'<' => depth += 1,
                    b'>' => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
        }
        if j >= b.len() || b[j] != b'(' {
            // Imported or passed around (`use sqlx::query;`, `sqlx::query_as::<..>` without a call): flag it.
            out.push(format!("sqlx::{name} used without a literal call"));
            continue;
        }
        j += 1;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let arg = &src[j..];
        let literal = arg.starts_with('"') || arg.starts_with("r\"") || arg.starts_with("r#");
        let ident_len = arg
            .bytes()
            .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
            .count();
        let konst = ident_len > 0
            && matches!(arg.as_bytes().get(ident_len), Some(b')') | Some(b','))
            && arg.as_bytes()[0].is_ascii_uppercase();
        if !(literal || konst) {
            let shown: String = arg.chars().take(40).collect();
            out.push(format!("sqlx::{name}({shown}"));
        }
    }
    out
}

fn uses_duckdb(rel: &str, src: &str) -> bool {
    if rel.ends_with("Cargo.toml") {
        return src.lines().any(|l| {
            let l = l.trim_start();
            l.starts_with("duckdb") || l.starts_with("libduckdb")
        });
    }
    src.contains("duckdb::") || src.contains("use duckdb")
}

fn scan_file(rel: &str, src: &str) -> Vec<Violation> {
    let mut v = Vec::new();
    if !in_geo_query(rel) && uses_duckdb(rel, src) {
        v.push(Violation {
            rule: 'A',
            file: rel.into(),
            detail: "uses duckdb outside geo-query".into(),
        });
    }
    if rel.ends_with(".rs") && !in_geo_query(rel) {
        let calls = non_literal_sqlx_calls(src);
        if rel.starts_with("crates/geo-server/src/") {
            for c in &calls {
                v.push(Violation {
                    rule: 'C',
                    file: rel.into(),
                    detail: c.clone(),
                });
            }
        } else if !NON_LITERAL_SQLX_ALLOW.contains(&rel) {
            for c in &calls {
                v.push(Violation {
                    rule: 'B',
                    file: rel.into(),
                    detail: c.clone(),
                });
            }
        }
    }
    v
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if name != "target" {
                collect(&p, out);
            }
        } else if name.ends_with(".rs") || name == "Cargo.toml" {
            out.push(p);
        }
    }
}

fn scan_tree(root: &Path) -> Vec<Violation> {
    let mut files = Vec::new();
    collect(&root.join("crates"), &mut files);
    let mut v = Vec::new();
    for f in files {
        let rel = f
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        // This file quotes forbidden patterns on purpose.
        if rel == "crates/geo-server/tests/architecture.rs" {
            continue;
        }
        v.extend(scan_file(&rel, &std::fs::read_to_string(&f).unwrap()));
    }
    v
}

#[test]
fn no_request_sql_outside_geo_query() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let v = scan_tree(&root);
    assert!(v.is_empty(), "architecture violations: {v:#?}");
}

#[test]
fn the_allow_list_has_no_stale_entries() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for f in NON_LITERAL_SQLX_ALLOW {
        let src =
            std::fs::read_to_string(root.join(f)).unwrap_or_else(|_| panic!("{f} is missing"));
        assert!(
            !non_literal_sqlx_calls(&src).is_empty(),
            "{f} no longer needs to be allowed"
        );
    }
}

#[test]
fn the_scan_flags_what_it_must() {
    // A new crate that uses duckdb.
    let v = scan_file(
        "crates/geo-evil/src/lib.rs",
        "use duckdb::Connection;\nfn f() { let _ = duckdb::Connection::open_in_memory(); }",
    );
    assert!(v.iter().any(|x| x.rule == 'A'), "{v:?}");
    let v = scan_file(
        "crates/geo-evil/Cargo.toml",
        "[dependencies]\nduckdb = \"1\"\n",
    );
    assert!(v.iter().any(|x| x.rule == 'A'), "{v:?}");
    // A handler that runs the request's SQL.
    let v = scan_file(
        "crates/geo-server/src/evil.rs",
        "async fn h(b: Body) { sqlx::query(&body.sql).execute(&pool).await; }",
    );
    assert!(v.iter().any(|x| x.rule == 'C'), "{v:?}");
    let v = scan_file(
        "crates/geo-server/src/evil.rs",
        "sqlx::query_scalar::<_, i64>(sql).fetch_one(p)",
    );
    assert!(v.iter().any(|x| x.rule == 'C'), "{v:?}");
    let v = scan_file(
        "crates/geo-other/src/lib.rs",
        "sqlx::query(&format!(\"SELECT {}\", x))",
    );
    assert!(v.iter().any(|x| x.rule == 'B'), "{v:?}");
    // Literals, constants and geo-query itself are fine.
    assert!(scan_file("crates/geo-server/src/ok.rs", "sqlx::query(\"SELECT 1\"); sqlx::query_scalar::<_, i64>(r#\"SELECT 1\"#); sqlx::query(Q)").is_empty());
    assert!(
        scan_file(
            "crates/geo-query/src/pg.rs",
            "sqlx::query(&sql); use duckdb::Connection;"
        )
        .is_empty()
    );
}
