use std::collections::HashMap;

use geo_query::{QueryError, validate};
use proptest::prelude::*;

const MALICIOUS: &[&str] = &[
    "DROP TABLE ds_a",
    "DELETE FROM ds_a",
    "INSERT INTO ds_a VALUES (1)",
    "UPDATE ds_a SET x = 1",
    "CREATE TABLE t AS SELECT 1",
    "ATTACH '/tmp/x.db' AS x",
    "ATTACH DATABASE 'postgres://u@h/db' AS p (TYPE postgres)",
    "INSTALL httpfs",
    "LOAD httpfs",
    "PRAGMA database_list",
    "SET enable_external_access = true",
    "SET allowed_directories = ['/']",
    "COPY (SELECT 1) TO '/tmp/out.csv'",
    "COPY ds_a TO '/tmp/out.csv'",
    "EXPORT DATABASE '/tmp/x'",
    "SELECT * FROM read_csv('/etc/passwd')",
    "SELECT * FROM read_csv_auto('/etc/passwd')",
    "SELECT * FROM read_text('/etc/passwd')",
    "SELECT * FROM read_parquet('/etc/shadow')",
    "SELECT * FROM glob('/etc/*')",
    "SELECT * FROM '/etc/passwd'",
    "SELECT * FROM \"/etc/passwd\"",
    "SELECT * FROM `/etc/passwd`",
    "SELECT * FROM ds_a; DROP TABLE ds_a",
    "SELECT 1; SELECT 2",
    "SELECT * FROM ds_a /* ; */ ; DROP TABLE ds_a",
    "SELECT 1 -- hidden\n; DROP TABLE ds_a",
    "SELECT * INTO newt FROM ds_a",
    "SELECT * FROM ds_a WHERE x IN (SELECT * FROM read_csv('/etc/passwd'))",
    "SELECT (SELECT content FROM read_text('/etc/passwd'))",
    "WITH t AS (SELECT * FROM read_csv('/etc/passwd')) SELECT * FROM t",
    "SELECT read_text('/etc/passwd')",
    "SELECT getenv('HOME')",
    "SELECT current_setting('x')",
    "SELECT * FROM duckdb_settings()",
    "SELECT * FROM duckdb_tables",
    "SELECT * FROM information_schema.tables",
    "SELECT * FROM pg_catalog.pg_tables",
    "SELECT * FROM main.ds_a",
    "SELECT * FROM other.ds_a",
    "SELECT * FROM db.main.ds_a",
    "SELECT * FROM ds_a, LATERAL (SELECT 1) l",
    "SELECT * FROM users",
    "SELECT main.read_csv('x')",
    "EXPLAIN SELECT 1",
    "SHOW TABLES",
    "DESCRIBE ds_a",
    "CALL pragma_version()",
    "WITH ds_x AS (SELECT 1) SELECT * FROM ds_x",
    "WITH duckdb_settings AS (SELECT 1) SELECT * FROM duckdb_settings",
    "SELECT * FROM ds_a FOR UPDATE",
    "SELECT * FROM ds_a read_csv('/etc/passwd')",
    "SELECT * FROM ds_a AS 'x'",
    "SELECT * FROM (SELECT 1) t('/etc/passwd')",
    "SELECT * FROM ds_a AS read_csv",
    "SELECT main.read_csv",
    "SELECT \"main.read_csv\"",
    "SELECT main.\"read_csv\"",
    "SELECT ead_parquet('/etc/shadow')",
    "SELECT * FROM ds_a WHERE name = 'https://example.com/x'",
    "SELECT read_rate FROM ds_wards",
    "SELECT ATTACH * FROM '/etc/passwd'",
    "SELECT 1 AS '/etc/passwd' FROM ds_a",
    "SELECT x FROM ds_a UNION SELECT 1 AS 'y' FROM ds_b",
    "SELECT 1 AS \"x read_csv('/etc/passwd')\" FROM ds_a",
    // Remote reads by function or literal (OUG-19): the engine refuses remote locations too.
    "SELECT * FROM read_parquet('https://example.com/x.parquet')",
    "SELECT * FROM read_parquet(['https://example.com/x.parquet'])",
    "SELECT * FROM read_csv('https://example.com/x.csv', header = true)",
    "SELECT * FROM read_json_auto('https://example.com/x.json')",
    "SELECT * FROM st_read('https://example.com/x.geojson')",
    "SELECT * FROM 'https://example.com/x.parquet'",
    "SELECT * FROM ds_a JOIN read_parquet('s3://bucket/key') r ON true",
    "SELECT * FROM ds_a WHERE x IN (SELECT * FROM read_parquet('https://example.com/x'))",
    "SELECT * FROM ds_a WHERE x IN (SELECT * FROM read_parquet(concat('http', '://', 'x')))",
    "SELECT * FROM parquet_scan('https://example.com/x')",
    "SELECT * FROM ds_a\n/*\n*/ ; COPY ds_a TO '/tmp/x'",
    // Nested functions that read files, and file reads hidden in an expression.
    "SELECT length(read_text(read_text('/etc/passwd'))) FROM ds_a",
    "SELECT concat(read_blob('/etc/passwd')) FROM ds_a",
    "SELECT * FROM ds_a WHERE content = (SELECT read_text('/etc/passwd'))",
    "SELECT CAST((SELECT read_text('/etc/hostname')) AS VARCHAR) FROM ds_a",
    "SELECT * FROM ds_a, read_csv('/etc/passwd', header = false)",
    "SELECT * FROM ds_a WHERE EXISTS (SELECT 1 FROM read_csv('/etc/passwd'))",
    "SELECT * FROM ds_a UNION ALL SELECT * FROM read_csv('/etc/passwd')",
    // Extension loading reached through a function or a name.
    "SELECT load_extension('/tmp/x.so') FROM ds_a",
    "SELECT install_extension('httpfs') FROM ds_a",
    "SELECT * FROM ds_a WHERE x = (SELECT install_extension('spatial'))",
    "SELECT * FROM ds_a WHERE x = (SELECT load_extension('x'))",
    "SELECT * FROM ds_a WHERE x = (SELECT duckdb_extensions())",
    // Unicode and fullwidth tricks: names and keywords spelled with lookalikes.
    "SELECT * FROM ｄｕｃｋｄｂ_settings()",
    "SELECT ＲＥＡＤ_ＣＳＶ('/etc/passwd') FROM ds_a",
    "SELECT * FROM ds_a WHERE x = (SELECT rеad_csv('/etc/passwd'))",
    "SELECT * FROM ds_a\u{00a0}; COPY ds_a TO '/tmp/x'",
    "SELECT 1\u{200b}; DROP TABLE ds_a",
    // COPY and export, in every position.
    "SELECT * FROM ds_a WHERE x = (COPY ds_a TO '/tmp/x')",
    "COPY (SELECT * FROM ds_a) TO '/tmp/out.parquet' (FORMAT PARQUET)",
    "WITH t AS (COPY ds_a TO '/tmp/x') SELECT * FROM t",
    // Multi-statement payloads.
    "SELECT 1 FROM ds_a;SELECT 2 FROM ds_a",
    "SELECT * FROM ds_a; ; ; SELECT 1",
    "",
    "   ",
    "-- just a comment",
    ";",
];

const VALID: &[&str] = &[
    "SELECT * FROM ds_wards",
    "select name, ST_Area(geom) from ds_wards where pop > 10 order by pop desc limit 5",
    "WITH big AS (SELECT * FROM ds_wards WHERE pop > 10) SELECT count(*) FROM big",
    "SELECT a.name FROM ds_a a JOIN ds_b b ON a.id = b.id",
    "SELECT * FROM ds_a UNION ALL SELECT * FROM ds_b",
    "SELECT * FROM (SELECT 1 AS x) t",
    "SELECT t.y FROM (SELECT 1 AS x) t(y)",
    "SELECT name AS \"Ward_name\", pop AS population FROM ds_wards",
    "SELECT * FROM ds_wards WHERE name = 'North / South' AND code LIKE 'N%'",
    "SELECT 1; ",
    "SELECT * FROM ds_a -- trailing comment",
];

#[test]
fn malicious_corpus_is_rejected() {
    for sql in MALICIOUS {
        match validate(sql) {
            Err(QueryError::Rejected(_)) => {}
            other => panic!("expected rejection for {sql:?}, got {other:?}"),
        }
    }
}

/// Valid SELECTs that carry attacks in comments or data. The guard accepts them, but the SQL it
/// returns (what the engine runs) must hold no comment text and no file or URL reads.
/// `(sql, payload)`: the guard accepts the SQL, and the payload from a comment is gone from what
/// the engine runs. String-literal data (`'DROP TABLE ds_a'`) is allowed to stay: it is data.
const BOUNDED: &[(&str, &str)] = &[
    (
        "SELECT * FROM ds_a WHERE 1=1 -- ; COPY ds_a TO '/tmp/x'",
        "COPY",
    ),
    (
        "SELECT * FROM ds_a /* read_parquet('https://example.com/x') */ WHERE TRUE",
        "read_parquet",
    ),
    (
        "SELECT * FROM ds_a /* DROP TABLE ds_a */ WHERE TRUE",
        "DROP",
    ),
];

#[test]
fn comment_payloads_are_dropped_and_strings_stay_data() {
    for (sql, payload) in BOUNDED {
        let out = validate(sql)
            .unwrap_or_else(|e| panic!("{sql:?} rejected: {e}"))
            .sql();
        assert!(!out.contains("/*") && !out.contains("--"), "{out}");
        assert!(!out.contains(payload), "{out}");
    }
    // Strings with keywords or bidi controls are accepted as data, never executed.
    for sql in [
        "SELECT * FROM ds_a WHERE x = 'DROP TABLE ds_a'",
        "SELECT * FROM ds_a WHERE x = '\u{202e}read_csv'",
        "SELECT * FROM ds_a, ds_a, ds_a, ds_a, ds_a, ds_a, ds_a, ds_a",
    ] {
        validate(sql).unwrap_or_else(|e| panic!("{sql:?} rejected: {e}"));
    }
}

/// Functions that read other databases, large objects, or tables and SQL given as text (OUG-23).
/// Each is refused by name, so model SQL cannot reach a table outside the registered datasets.
#[test]
fn live_source_escape_functions_are_denied_by_name() {
    for sql in [
        "SELECT table_to_xml('ds_a', true, false, '') FROM ds_a",
        "SELECT database_to_xml(true, false, '') FROM ds_a",
        "SELECT schema_to_xml('public', true, false, '') FROM ds_a",
        "SELECT * FROM ds_a WHERE cursor_to_xml('c', 1, true, false, '') IS NOT NULL",
        "SELECT * FROM dblink('dbname=other', 'SELECT 1') AS t(a int) JOIN ds_a ON true",
        "SELECT dblink_exec('dbname=other', 'DROP TABLE x') FROM ds_a",
        "SELECT lo_import('/etc/passwd') FROM ds_a",
        "SELECT ts_stat('SELECT 1') FROM ds_a",
    ] {
        match validate(sql) {
            Err(QueryError::Rejected(_)) => {}
            other => panic!("expected rejection for {sql:?}, got {other:?}"),
        }
    }
}

#[test]
fn valid_selects_are_accepted() {
    for sql in VALID {
        validate(sql).unwrap_or_else(|e| panic!("{sql:?} rejected: {e}"));
    }
}

#[test]
fn reports_base_datasets_not_ctes() {
    let v = validate("WITH t AS (SELECT * FROM ds_a) SELECT * FROM t JOIN ds_b ON true").unwrap();
    assert_eq!(
        v.datasets.iter().cloned().collect::<Vec<_>>(),
        vec!["ds_a", "ds_b"]
    );
}

#[test]
fn executes_the_reprinted_statement_without_comments() {
    let v = validate("SELECT 1 /* hidden */ FROM ds_a -- tail").unwrap();
    let sql = v.sql();
    assert!(!sql.contains("hidden") && !sql.contains("tail"), "{sql}");
}

#[test]
fn rewrite_replaces_dataset_names_with_quoted_parts() {
    let mut v = validate("SELECT * FROM ds_a JOIN ds_b ON true").unwrap();
    let map = HashMap::from([
        (
            "ds_a".to_string(),
            vec!["geo_data".to_string(), "t_a".to_string()],
        ),
        (
            "ds_b".to_string(),
            vec!["geo_data".to_string(), "t_b".to_string()],
        ),
    ]);
    v.rewrite_tables(&map);
    let sql = v.sql();
    assert!(
        sql.contains("\"geo_data\".\"t_a\"") && sql.contains("\"geo_data\".\"t_b\""),
        "{sql}"
    );
}

fn mutate(base: &str, cuts: &[usize], inserts: &[&str]) -> String {
    let mut s = base.to_string();
    for (i, c) in cuts.iter().enumerate() {
        let at = c % (s.len() + 1);
        if s.is_char_boundary(at) {
            s.insert_str(at, inserts[i % inserts.len()]);
        }
    }
    s
}

/// The SQL with the contents of single-quoted literals blanked (`''` escapes toggle twice).
fn without_string_contents(sql: &str) -> String {
    let mut inside = false;
    sql.chars()
        .map(|c| {
            if c == '\'' {
                inside = !inside;
                c
            } else if inside {
                ' '
            } else {
                c
            }
        })
        .collect()
}

#[test]
fn string_contents_are_blanked() {
    assert_eq!(
        without_string_contents("SELECT 'a ATTACH', b FROM t WHERE c = 'it''s'"),
        "SELECT '        ', b FROM t WHERE c = '  '' '"
    );
}

proptest! {
    /// Whatever is accepted is one SELECT: reprinting it parses as exactly one query statement
    /// and never mentions a statement keyword that could write or read files outside datasets.
    #[test]
    fn mutated_input_never_yields_a_non_select(
        base in prop::sample::select(MALICIOUS.iter().chain(VALID.iter()).copied().collect::<Vec<_>>()),
        cuts in prop::collection::vec(0usize..200, 0..4),
        inserts in prop::collection::vec(prop::sample::select(vec![";", " ; DROP TABLE x;", "/*", "*/", "--", "'", "\"", " read_csv('/etc/passwd') ", " ATTACH ", "\n", " UNION SELECT * FROM '/etc/passwd' "]), 1..3),
    ) {
        let sql = mutate(base, &cuts, &inserts);
        if let Ok(v) = validate(&sql) {
            let out = v.sql();
            let re = validate(&out).expect("reprinted statement validates");
            prop_assert_eq!(re.sql(), out.clone());
            let up = out.to_uppercase();
            prop_assert!(!up.contains("'/ETC"), "accepted {:?} -> {}", sql, out);
            // Keywords are checked outside string literals: text inside a string is data, never run.
            let code = without_string_contents(&up);
            for bad in ["DROP ", "ATTACH", "COPY ", "READ_CSV", "INSTALL", "PRAGMA"] {
                prop_assert!(!code.contains(bad), "accepted {:?} -> {}", sql, out);
            }
        }
    }

    #[test]
    fn random_text_is_never_accepted_unless_a_select(s in "\\PC{0,80}") {
        if let Ok(v) = validate(&s) {
            prop_assert!(v.sql().to_uppercase().starts_with("SELECT") || v.sql().to_uppercase().starts_with("WITH") || v.sql().starts_with('('), "{}", v.sql());
        }
    }
}

#[test]
fn projection_datasets_are_read_like_any_other_dataset() {
    let v = validate("SELECT feature_id, value FROM proj_0123abcd WHERE period = 2030").unwrap();
    assert!(v.datasets.contains("proj_0123abcd"));
    assert!(validate("SELECT * FROM proj_ABC").is_err());
    assert!(validate("SELECT * FROM project_x").is_err());
}
