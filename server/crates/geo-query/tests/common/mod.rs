#![allow(dead_code)]
use std::path::PathBuf;

use geo_query::duck::{Dataset, Options};

/// `GEO_DUCKDB_EXTENSION_DIR` (set in .arya/compose.yml and baked into .arya/Dockerfile). Runs on an
/// image built before that step fall back to the shared cache directory the same step fills.
pub fn extension_dir() -> PathBuf {
    match std::env::var("GEO_DUCKDB_EXTENSION_DIR") {
        Ok(v) if !v.is_empty() && PathBuf::from(&v).is_dir() => PathBuf::from(v),
        _ => PathBuf::from("/cache/duckdb-extensions"),
    }
}

pub fn opts(timeout_ms: u64, max_rows: u32) -> Options {
    Options {
        extension_dir: extension_dir(),
        timeout_ms,
        max_rows,
        max_estimated_rows: u64::MAX,
    }
}

pub fn testdata(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name);
    std::fs::canonicalize(p)
        .unwrap()
        .to_string_lossy()
        .to_string()
}

pub fn wards() -> Dataset {
    Dataset {
        id: "ds_wards".into(),
        location: testdata("nairobi_wards_sample.geoparquet"),
    }
}

pub fn stages() -> Dataset {
    Dataset {
        id: "ds_stages".into(),
        location: testdata("stages_sample.geoparquet"),
    }
}

/// Run one statement given as text, retrying the cluster-wide role races that parallel test
/// databases can hit (the same retry as migration `0004`). The SQL is not printed: it may hold a password.
pub async fn exec(pool: &sqlx::PgPool, sql: &str) {
    let mut attempt = 0u64;
    loop {
        match sqlx::query(sql).execute(pool).await {
            Ok(_) => return,
            Err(e) => {
                let code = e
                    .as_database_error()
                    .and_then(|d| d.code().map(|c| c.to_string()));
                let racing = matches!(code.as_deref(), Some("XX000" | "42710" | "23505"));
                attempt += 1;
                if !racing || attempt >= 40 {
                    panic!("statement failed: {e}");
                }
                tokio::time::sleep(std::time::Duration::from_millis(50 * attempt)).await;
            }
        }
    }
}

/// A URL for `role` on the same server and database as `db_url`.
pub fn role_url(db_url: &str, role: &str, password: &str) -> String {
    let rest = db_url.split_once("://").expect("a postgres URL").1;
    let host = rest.rsplit_once('@').expect("credentials in the URL").1;
    format!("postgres://{role}:{password}@{host}")
}
