//! The SQL guard: parse with sqlparser, accept exactly one SELECT, deny by default.
//!
//! Callers never execute the request text. They execute `Validated::sql()`, which is the
//! parsed statement printed back, so comments and anything the parser did not keep are gone.

use std::collections::{BTreeSet, HashMap};
use std::ops::ControlFlow;

use sqlparser::ast::{
    Expr, Ident, ObjectName, ObjectNamePart, Query, SelectItem, SetExpr, Statement, TableAlias,
    TableFactor, Visit, Visitor, visit_relations_mut,
};
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;

use crate::error::QueryError;

const MAX_SQL_BYTES: usize = 64 * 1024;

/// Function names (last path part, lower case) that are denied, by exact name or prefix.
const DENIED_PREFIXES: &[&str] = &[
    // Live PostGIS sources (OUG-23): these reach other databases, large objects, or tables and SQL
    // given as text, so model SQL must not name them. Without them, "a query naming an unregistered
    // table is rejected" would not hold on a connection pool.
    "dblink",
    "lo_",
    "table_to",
    "schema_to",
    "database_to",
    "cursor_to",
    "ts_stat",
    "read_",
    "write_",
    "parquet_",
    "glob",
    "pg_",
    "duckdb_",
    "sniff_",
    "scan_",
    "copy_",
    "st_read",
    "st_write",
    "load_",
    "install_",
    "force_",
    "which_",
    "current_setting",
    "getenv",
    "query",
    "iceberg_",
    "delta_",
    "json_read",
    "csv_",
    "sqlite_",
    "postgres_",
    "mysql_",
    "excel_",
    "http_",
    "httpfs",
    "icu_",
    "enable_",
    "disable_",
    "set_",
    "checkpoint",
    "export_",
    "import_",
    "prepare",
    "pragma_",
    "summary",
    "unnest_file",
    "from_",
    "to_file",
    "list_files",
    "text_",
    "repeat_row",
    "range_files",
    "kill",
    "shell",
    "system",
    "getvariable",
    "setseed",
];

/// Prefixes a CTE name may not use, so it can never stand in for a built-in view.
const DENIED_CTE_PREFIXES: &[&str] = &["ds_", "duckdb_", "pg_", "sqlite_", "information_"];

/// A statement the guard accepted.
#[derive(Debug, Clone)]
pub struct Validated {
    statement: Statement,
    /// `ds_*` names used as base tables (never CTE names).
    pub datasets: BTreeSet<String>,
}

impl Validated {
    /// The statement to execute: the parsed query printed back.
    pub fn sql(&self) -> String {
        self.statement.to_string()
    }

    /// Replace each `ds_*` base table with a (schema-qualified) name from `map`.
    /// Names are built by the caller from registry data, never from the request.
    pub fn rewrite_tables(&mut self, map: &HashMap<String, Vec<String>>) {
        let _ = visit_relations_mut(&mut self.statement, |name: &mut ObjectName| {
            if let Some(id) = single_ident(name)
                && let Some(parts) = map.get(&id)
            {
                name.0 = parts
                    .iter()
                    .map(|p| ObjectNamePart::Identifier(Ident::with_quote('"', p.clone())))
                    .collect();
            }
            ControlFlow::<()>::Continue(())
        });
    }
}

fn single_ident(name: &ObjectName) -> Option<String> {
    match name.0.as_slice() {
        [ObjectNamePart::Identifier(i)] => Some(i.value.clone()),
        _ => None,
    }
}

fn valid_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !s.as_bytes()[0].is_ascii_digit()
}

fn is_dataset_name(s: &str) -> bool {
    (s.starts_with("ds_") || s.starts_with("proj_")) && valid_ident(s)
}

struct Walker {
    ctes: BTreeSet<String>,
    datasets: BTreeSet<String>,
}

fn reject<T>(msg: impl Into<String>) -> ControlFlow<QueryError, T> {
    ControlFlow::Break(QueryError::rejected(msg))
}

/// A table alias names things; it never holds a string or a typed column list.
fn check_alias(alias: &Option<TableAlias>) -> ControlFlow<QueryError> {
    let Some(a) = alias else {
        return ControlFlow::Continue(());
    };
    let strings = a.name.quote_style == Some('\'')
        || a.columns
            .iter()
            .any(|c| c.name.quote_style == Some('\'') || c.data_type.is_some());
    if strings {
        return reject("Table aliases must be names, not strings.");
    }
    for c in &a.columns {
        check_name(&c.name)?;
    }
    check_name(&a.name)
}

/// Unquoted names spelled like statement keywords only appear when the parser read a broken
/// statement as an expression; they are never needed in a SELECT over datasets.
const STATEMENT_WORDS: &[&str] = &[
    "ATTACH", "DETACH", "COPY", "DROP", "INSTALL", "LOAD", "PRAGMA", "EXPORT", "IMPORT", "FROM",
    "SELECT", "INSERT", "UPDATE", "DELETE", "CREATE", "ALTER", "CALL", "SET",
];

fn fold_fullwidth(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn check_name(i: &Ident) -> ControlFlow<QueryError> {
    let odd = |c: char| c.is_whitespace() || "'\"`;()[].".contains(c);
    if i.value.chars().any(odd) || i.value.contains("--") || i.value.contains("/*") {
        return reject("Names cannot hold spaces, dots, quotes, brackets, semicolons or comments.");
    }
    // Fullwidth forms (U+FF01..U+FF5E) fold to ASCII, so `ＲＥＡＤ_ＣＳＶ` is checked as `read_csv`.
    let folded = fold_fullwidth(&i.value);
    let n = folded.to_ascii_lowercase();
    if DENIED_PREFIXES.iter().any(|p| n.starts_with(p)) {
        return reject(format!(
            "The name {} looks like a function that is not allowed.",
            i.value
        ));
    }
    if i.quote_style.is_none() && STATEMENT_WORDS.contains(&folded.to_ascii_uppercase().as_str()) {
        return reject(format!("{} cannot be used as a name.", i.value));
    }
    ControlFlow::Continue(())
}

/// Model SQL reads datasets by ID, so a string that names a file or URL is never needed.
fn looks_like_a_location(text: &str) -> bool {
    let t = text.trim_start();
    ["/", "~", "./", "../", "\\"]
        .iter()
        .any(|p| t.starts_with(p))
        || t.contains("://")
}

/// Column aliases in every SELECT of a query body (set operations included) are names, not strings.
fn check_projection(body: &SetExpr) -> ControlFlow<QueryError> {
    match body {
        SetExpr::Select(s) => {
            for item in &s.projection {
                if let SelectItem::ExprWithAlias { alias, .. } = item {
                    if alias.quote_style == Some('\'') {
                        return reject("Column aliases must be names, not strings.");
                    }
                    check_name(alias)?;
                }
            }
            ControlFlow::Continue(())
        }
        SetExpr::SetOperation { left, right, .. } => {
            check_projection(left)?;
            check_projection(right)
        }
        _ => ControlFlow::Continue(()),
    }
}

impl Visitor for Walker {
    type Break = QueryError;

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<Self::Break> {
        if !q.locks.is_empty()
            || q.for_clause.is_some()
            || q.settings.is_some()
            || q.format_clause.is_some()
        {
            return reject("Only a plain SELECT is allowed.");
        }
        match q.body.as_ref() {
            SetExpr::Select(s) => {
                if s.into.is_some() {
                    return reject("SELECT INTO is not allowed.");
                }
            }
            SetExpr::Query(_) | SetExpr::SetOperation { .. } | SetExpr::Values(_) => {}
            _ => return reject("Only SELECT statements are allowed."),
        }
        check_projection(&q.body)?;
        if let Some(with) = &q.with {
            for cte in &with.cte_tables {
                let name = &cte.alias.name;
                if name.quote_style == Some('\'') {
                    return reject("Invalid common table expression name.");
                }
                let v = name.value.as_str();
                if !valid_ident(v) || DENIED_CTE_PREFIXES.iter().any(|p| v.starts_with(p)) {
                    return reject(format!(
                        "The name {v:?} cannot be used for a WITH query (use lower case letters, digits and _, and not ds_, duckdb_, pg_)."
                    ));
                }
                self.ctes.insert(v.to_string());
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, t: &TableFactor) -> ControlFlow<Self::Break> {
        match t {
            TableFactor::Table {
                args,
                with_hints,
                version,
                partitions,
                json_path,
                sample,
                index_hints,
                alias,
                ..
            } => {
                if args.is_some()
                    || !with_hints.is_empty()
                    || version.is_some()
                    || !partitions.is_empty()
                    || json_path.is_some()
                    || sample.is_some()
                    || !index_hints.is_empty()
                {
                    return reject("Table functions and table options are not allowed.");
                }
                check_alias(alias)
            }
            TableFactor::Derived {
                lateral: false,
                alias,
                ..
            } => check_alias(alias),
            TableFactor::NestedJoin { alias, .. } => check_alias(alias),
            _ => reject("Only dataset tables and subqueries are allowed in FROM."),
        }
    }

    fn pre_visit_relation(&mut self, name: &ObjectName) -> ControlFlow<Self::Break> {
        let [ObjectNamePart::Identifier(i)] = name.0.as_slice() else {
            return reject("Table names cannot be qualified with a schema or catalog.");
        };
        if i.quote_style == Some('\'') || i.quote_style == Some('`') {
            return reject("Files and strings are not allowed as tables.");
        }
        let v = i.value.as_str();
        if self.ctes.contains(v) {
            return ControlFlow::Continue(());
        }
        if is_dataset_name(v) {
            self.datasets.insert(v.to_string());
            return ControlFlow::Continue(());
        }
        reject(format!(
            "Unknown table {v:?}: reference datasets by ID, for example FROM ds_wards_2022."
        ))
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<Self::Break> {
        match e {
            Expr::Value(v) => match v.value.clone().into_string() {
                Some(text) if looks_like_a_location(&text) => {
                    reject("Strings cannot name files or URLs; reference datasets by ID.")
                }
                _ => ControlFlow::Continue(()),
            },
            Expr::Identifier(i) => check_name(i),
            Expr::CompoundIdentifier(parts) => parts.iter().try_for_each(check_name),
            Expr::Function(f) => {
                let [ObjectNamePart::Identifier(i)] = f.name.0.as_slice() else {
                    return reject("Qualified function names are not allowed.");
                };
                // No function in the allowed set has a non-ASCII name; lookalike letters (fullwidth
                // or Cyrillic) are refused rather than matched.
                if !i.value.is_ascii() {
                    return reject("Function names must use ASCII letters.");
                }
                check_name(i)?;
                let n = i.value.to_ascii_lowercase();
                if DENIED_PREFIXES.iter().any(|p| n.starts_with(p)) {
                    return reject(format!("The function {n} is not allowed."));
                }
                ControlFlow::Continue(())
            }
            _ => ControlFlow::Continue(()),
        }
    }
}

/// Validate request SQL. Accepts exactly one SELECT (CTEs allowed) over `ds_*` tables.
pub fn validate(sql: &str) -> Result<Validated, QueryError> {
    if sql.len() > MAX_SQL_BYTES {
        return Err(QueryError::rejected("The query is too long."));
    }
    if sql.contains('\0') {
        return Err(QueryError::rejected("The query is not valid text."));
    }
    let mut stmts = Parser::parse_sql(&DuckDbDialect {}, sql)
        .map_err(|e| QueryError::rejected(format!("Could not parse the query: {e}")))?;
    if stmts.len() != 1 {
        return Err(QueryError::rejected("Send exactly one SELECT statement."));
    }
    let statement = stmts.remove(0);
    if !matches!(statement, Statement::Query(_)) {
        return Err(QueryError::rejected("Only SELECT statements are allowed."));
    }
    let mut w = Walker {
        ctes: BTreeSet::new(),
        datasets: BTreeSet::new(),
    };
    if let ControlFlow::Break(e) = statement.visit(&mut w) {
        return Err(e);
    }
    Ok(Validated {
        statement,
        datasets: w.datasets,
    })
}
