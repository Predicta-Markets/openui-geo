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
