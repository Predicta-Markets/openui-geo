//! DuckDB execution: one locked, in-memory connection per query.
//!
//! Datasets are views over local GeoParquet files. After the views exist the connection is
//! locked: external access is off except the dataset files, and the configuration cannot change.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use duckdb::arrow::array::RecordBatch;
use duckdb::arrow::datatypes::SchemaRef;
use duckdb::{Config, Connection};

use crate::arrow::{rebatch, with_geoarrow};
use crate::error::QueryError;
use crate::estimate;

/// Limits and the extension directory for one engine.
#[derive(Debug, Clone)]
pub struct Options {
    /// Directory holding the pre-installed `spatial` and `h3` extensions (`GEO_DUCKDB_EXTENSION_DIR`).
    pub extension_dir: PathBuf,
    pub timeout_ms: u64,
    pub max_rows: u32,
    /// Reject a query whose planner estimate is above this (`GEO_QUERY_MAX_ESTIMATED_ROWS`).
    pub max_estimated_rows: u64,
}

/// A dataset the caller may read: registry ID and a local file location.
#[derive(Debug, Clone)]
pub struct Dataset {
    pub id: String,
    pub location: String,
}

/// Rows and schema of a result. `overflow` is true when the query had more than `max_rows`
/// rows; `batches` then holds exactly `max_rows` rows.
#[derive(Debug)]
pub struct Output {
    pub schema: SchemaRef,
    pub batches: Vec<RecordBatch>,
    pub overflow: bool,
    pub geometry_columns: Vec<String>,
}

impl Output {
    pub fn rows(&self) -> usize {
        self.batches.iter().map(|b| b.num_rows()).sum()
    }
}

fn engine(e: impl std::fmt::Display) -> QueryError {
    QueryError::Engine(format!("{e}"))
}

/// Shown instead of DuckDB's "function does not exist" when the h3 extension did not load.
const H3_NOT_LOADED: &str = "h3 extension not loaded from GEO_DUCKDB_EXTENSION_DIR; install it there as server/Dockerfile does";

fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// A location is local when it has no URL scheme.
fn local_path(d: &Dataset) -> Result<PathBuf, QueryError> {
    let loc = d.location.as_str();
    if loc.contains("://")
        || loc.starts_with("s3:")
        || loc.starts_with("gs:")
        || loc.starts_with("az:")
    {
        return Err(QueryError::DatasetUnsupportedLocation(format!(
            "Dataset {} is stored at a remote location; only local datasets can be queried for now.",
            d.id
        )));
    }
    std::fs::canonicalize(loc).map_err(|_| {
        QueryError::Engine(format!(
            "The file of dataset {} is missing on the server.",
            d.id
        ))
    })
}

/// A new in-memory engine with `spatial` loaded (required) and `h3` (soft). Returns whether h3 loaded.
///
/// Only the LOADs need community extensions allowed. The server never runs INSTALL. The flag is
/// switched off again before anything else runs, so the lock in `prepare` leaves it off.
fn open(opts: &Options) -> Result<(Connection, bool), QueryError> {
    let dir = opts.extension_dir.to_string_lossy().to_string();
    let config = Config::default()
        .enable_autoload_extension(false)
        .and_then(|c| c.with("autoinstall_known_extensions", "false"))
        .and_then(|c| c.with("allow_community_extensions", "true"))
        .and_then(|c| c.with("extension_directory", &dir))
        .map_err(engine)?;
    let conn = Connection::open_in_memory_with_flags(config).map_err(engine)?;
    conn.execute_batch("LOAD spatial;").map_err(|e| {
        QueryError::Engine(format!(
            "spatial extension not found in GEO_DUCKDB_EXTENSION_DIR ({dir}); see .arya/Dockerfile ({e})"
        ))
    })?;
    // h3 is a community extension and a soft dependency: without it only h3_* queries fail
    // (see `with_h3_hint`), and every other query and the start-up still work.
    let h3 = conn.execute_batch("LOAD h3;").is_ok();
    conn.execute_batch("SET allow_community_extensions = false;")
        .map_err(engine)?;
    Ok((conn, h3))
}

/// Fail early (at start-up) when the spatial extension cannot be loaded.
pub fn check_extension(extension_dir: &Path) -> Result<(), String> {
    let opts = Options {
        extension_dir: extension_dir.to_path_buf(),
        timeout_ms: 1000,
        max_rows: 1,
        max_estimated_rows: u64::MAX,
    };
    open(&opts).map(|_| ()).map_err(|e| e.to_string())
}

/// Whether the h3 extension loads from `extension_dir`. Start-up uses it to log a warning.
pub fn h3_available(extension_dir: &Path) -> bool {
    let opts = Options {
        extension_dir: extension_dir.to_path_buf(),
        timeout_ms: 1000,
        max_rows: 1,
        max_estimated_rows: u64::MAX,
    };
    open(&opts).map(|(_, h3)| h3).unwrap_or(false)
}

/// When h3 is not loaded and the engine reports a missing h3 function, say so plainly.
fn with_h3_hint(e: QueryError, h3_loaded: bool) -> QueryError {
    match e {
        QueryError::Engine(msg) if !h3_loaded && msg.to_ascii_lowercase().contains("h3_") => {
            QueryError::Engine(H3_NOT_LOADED.to_string())
        }
        other => other,
    }
}

/// Views over the dataset files, then the lock. `also_allow` lists extra paths a trusted
/// caller (materialize) may write to.
fn prepare(
    opts: &Options,
    datasets: &[Dataset],
    also_allow: &[PathBuf],
) -> Result<(Connection, bool), QueryError> {
    let (conn, h3) = open(opts)?;
    let mut allowed: Vec<String> = Vec::new();
    for d in datasets {
        let p = local_path(d)?;
        let p = p.to_string_lossy().to_string();
        conn.execute_batch(&format!(
            "CREATE VIEW {} AS SELECT * FROM read_parquet({});",
            ident(&d.id),
            lit(&p)
        ))
        .map_err(engine)?;
        allowed.push(p);
    }
    for p in also_allow {
        allowed.push(p.to_string_lossy().to_string());
    }
    let list = allowed
        .iter()
        .map(|p| lit(p))
        .collect::<Vec<_>>()
        .join(", ");
    // allowed_paths (exact files) must be set before external access is switched off.
    conn.execute_batch(&format!(
        "SET allowed_paths = [{list}]; SET enable_external_access = false; SET lock_configuration = true;"
    ))
    .map_err(engine)?;
    Ok((conn, h3))
}

fn describe(conn: &Connection, sql: &str) -> Result<Vec<(String, String)>, QueryError> {
    let mut stmt = conn
        .prepare(&format!("DESCRIBE SELECT * FROM ({sql})"))
        .map_err(engine)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(engine)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(engine)?);
    }
    Ok(out)
}

/// The planner's largest row estimate for `sql`. `EXPLAIN` only plans, so nothing runs.
fn estimate_rows(conn: &Connection, sql: &str) -> Result<Option<u64>, QueryError> {
    let mut stmt = conn
        .prepare(&format!("EXPLAIN (FORMAT JSON) {sql}"))
        .map_err(engine)?;
    let parts = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(engine)?;
    let mut best: Option<u64> = None;
    for part in parts {
        let text = part.map_err(engine)?;
        // Unreadable plan output means "no estimate": the timeout still applies.
        let Ok(plan) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if let Some(n) = estimate::largest(&plan, "Estimated Cardinality") {
            best = Some(best.map_or(n, |b| b.max(n)));
        }
    }
    Ok(best)
}

fn geometry_columns(conn: &Connection, sql: &str) -> Result<Vec<(String, bool)>, QueryError> {
    Ok(describe(conn, sql)?
        .into_iter()
        .map(|(n, t)| (n, t.to_ascii_uppercase().starts_with("GEOMETRY")))
        .collect())
}

/// Run `sql` (already validated, or built by the server) with the row limit and timeout.
fn execute(conn: Connection, opts: &Options, sql: &str) -> Result<Output, QueryError> {
    let timed_out = Arc::new(AtomicBool::new(false));
    let handle = conn.interrupt_handle();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let flag = timed_out.clone();
    let timeout = Duration::from_millis(opts.timeout_ms);
    let timer = std::thread::spawn(move || {
        if done_rx.recv_timeout(timeout).is_err() {
            flag.store(true, Ordering::SeqCst);
            handle.interrupt();
        }
    });
    let result = (|| {
        estimate::check(estimate_rows(&conn, sql)?, opts.max_estimated_rows)?;
        let cols = geometry_columns(&conn, sql)?;
        let select = cols
            .iter()
            .map(|(n, geom)| {
                if *geom {
                    format!("ST_AsWKB({0}) AS {0}", ident(n))
                } else {
                    ident(n)
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let limit = opts.max_rows as u64 + 1;
        let wrapped = format!("SELECT {select} FROM ({sql}) LIMIT {limit}");
        let mut stmt = conn.prepare(&wrapped).map_err(engine)?;
        let arrow = stmt.query_arrow([]).map_err(engine)?;
        let schema = arrow.get_schema();
        let mut batches: Vec<RecordBatch> = arrow.collect();
        let geometry: Vec<String> = cols
            .iter()
            .filter(|(_, g)| *g)
            .map(|(n, _)| n.clone())
            .collect();
        let total: usize = batches.iter().map(|b| b.num_rows()).sum();
        let overflow = total > opts.max_rows as usize;
        if overflow {
            let mut keep = opts.max_rows as usize;
            let mut cut = Vec::new();
            for b in batches.drain(..) {
                if keep == 0 {
                    break;
                }
                let n = b.num_rows().min(keep);
                cut.push(b.slice(0, n));
                keep -= n;
            }
            batches = cut;
        }
        let schema = with_geoarrow(&schema, &geometry);
        let batches = rebatch(&schema, batches)?;
        Ok(Output {
            schema,
            batches,
            overflow,
            geometry_columns: geometry,
        })
    })();
    let _ = done_tx.send(());
    let _ = timer.join();
    if timed_out.load(Ordering::SeqCst) {
        return Err(QueryError::Timeout(opts.timeout_ms));
    }
    result
}

/// Hard wall-clock cutoff around blocking engine work, in case the engine's interrupt does not stop it.
pub async fn with_deadline<T: Send + 'static>(
    timeout_ms: u64,
    work: impl FnOnce() -> Result<T, QueryError> + Send + 'static,
) -> Result<T, QueryError> {
    let grace = Duration::from_millis(timeout_ms + 1000);
    match tokio::time::timeout(grace, tokio::task::spawn_blocking(work)).await {
        Err(_) => Err(QueryError::Timeout(timeout_ms)),
        Ok(Err(e)) => Err(engine(format!("query task failed: {e}"))),
        Ok(Ok(r)) => r,
    }
}

/// Run guard-validated SQL over the datasets.
pub async fn run(
    opts: &Options,
    datasets: Vec<Dataset>,
    sql: String,
) -> Result<Output, QueryError> {
    let opts = opts.clone();
    let t = opts.timeout_ms;
    with_deadline(t, move || {
        let (conn, h3) = prepare(&opts, &datasets, &[])?;
        execute(conn, &opts, &sql).map_err(|e| with_h3_hint(e, h3))
    })
    .await
}

/// Where a materialized result was written.
#[derive(Debug)]
pub struct Materialized {
    pub path: PathBuf,
    pub rows: i64,
    pub columns: Vec<(String, String)>,
}

/// Write the result of validated SQL to `derived_dir/<file_name>` as Parquet. The path is built
/// here from a server-chosen file name and checked to be inside `derived_dir`.
pub async fn materialize(
    opts: &Options,
    datasets: Vec<Dataset>,
    sql: String,
    derived_dir: PathBuf,
    file_name: String,
) -> Result<Materialized, QueryError> {
    let opts = opts.clone();
    let t = opts.timeout_ms;
    with_deadline(t, move || {
        if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
            return Err(QueryError::Engine("invalid derived file name".into()));
        }
        std::fs::create_dir_all(&derived_dir).map_err(engine)?;
        let dir = std::fs::canonicalize(&derived_dir).map_err(engine)?;
        let path = dir.join(&file_name);
        if path.parent() != Some(dir.as_path()) {
            return Err(QueryError::Engine(
                "derived path escapes its directory".into(),
            ));
        }
        // A separate connection from any query: it may write to this one path only.
        let (conn, h3) = prepare(&opts, &datasets, std::slice::from_ref(&path))?;
        let timed_out = Arc::new(AtomicBool::new(false));
        let handle = conn.interrupt_handle();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let flag = timed_out.clone();
        let timeout = Duration::from_millis(opts.timeout_ms);
        let timer = std::thread::spawn(move || {
            if done_rx.recv_timeout(timeout).is_err() {
                flag.store(true, Ordering::SeqCst);
                handle.interrupt();
            }
        });
        let result = (|| {
            estimate::check(
                estimate_rows(&conn, &sql).map_err(|e| with_h3_hint(e, h3))?,
                opts.max_estimated_rows,
            )?;
            let columns = geometry_columns(&conn, &sql)
                .map_err(|e| with_h3_hint(e, h3))?
                .into_iter()
                .map(|(n, g)| {
                    (
                        n,
                        if g {
                            "geometry".to_string()
                        } else {
                            String::new()
                        },
                    )
                })
                .collect::<Vec<_>>();
            let rows: i64 = conn
                .query_row(
                    &format!(
                        "COPY (SELECT * FROM ({sql})) TO {} (FORMAT PARQUET)",
                        lit(&path.to_string_lossy())
                    ),
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| with_h3_hint(engine(e), h3))?;
            Ok(Materialized {
                path: path.clone(),
                rows,
                columns,
            })
        })();
        let _ = done_tx.send(());
        let _ = timer.join();
        if timed_out.load(Ordering::SeqCst) {
            let _ = std::fs::remove_file(&path);
            return Err(QueryError::Timeout(opts.timeout_ms));
        }
        if result.is_err() {
            let _ = std::fs::remove_file(&path);
        }
        result
    })
    .await
}

/// Execute `sql` exactly as given on a locked connection, with no guard and no wrapper.
/// For tests that prove the engine's own lock holds when the guard is bypassed.
pub fn probe(opts: &Options, datasets: &[Dataset], sql: &str) -> Result<(), QueryError> {
    let (conn, _) = prepare(opts, datasets, &[])?;
    conn.execute_batch(sql).map_err(engine)
}
