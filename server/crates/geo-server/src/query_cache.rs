//! Local copies of `s3://` dataset files, so the guarded query path can read them.
//!
//! The query engine reads only local files: DuckDB's `httpfs` stays blocked and no request can name
//! a path or a URL. A dataset registered by `s3://` URL, or uploaded to managed storage, is copied
//! here by the server first, and the query reads that copy.
//!
//! - **Which files.** Only a dataset the caller was already allowed to read (`readable`), and only
//!   through its registered `s3://` location. The copy's name is made from the dataset ID and the
//!   location, never from the request, and the query engine is allowed that one path only.
//! - **How much.** One file is at most `GEO_QUERY_CACHE_MAX_FILE_BYTES` and the folder at most
//!   `GEO_QUERY_CACHE_MAX_BYTES`; the oldest copies are removed first.
//! - **How long.** A copy is used for `GEO_QUERY_CACHE_TTL_SECS`, then the file is read again, so a
//!   file a host replaced at the same URL is picked up. A deleted or expired dataset can no longer be
//!   read, so its copy is unreachable, and the sweep removes it within the TTL.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use geo_query::QueryError;
use geo_registry::{Dataset, RegistryError};
use sha2::{Digest, Sha256};

use crate::app::AppState;

/// The location the query engine should read for `d`: the registered location when it is a local
/// file, a fresh local copy when it is an `s3://` object. Other schemes are left as they are and
/// the engine refuses them.
pub async fn local_location(state: &AppState, d: &Dataset) -> Result<String, QueryError> {
    if !d.location.starts_with("s3://") {
        return Ok(d.location.clone());
    }
    let cfg = &state.config;
    let dir = PathBuf::from(&cfg.query_cache_dir);
    let ttl = Duration::from_secs(cfg.query_cache_ttl_secs);
    let path = dir.join(copy_name(&d.id, &d.location));
    if is_fresh(&path, ttl) {
        return Ok(path.to_string_lossy().into_owned());
    }
    let unreadable = |why: &str| {
        QueryError::DatasetUnsupportedLocation(format!(
            "Dataset {} could not be read from storage: {why}.",
            d.id
        ))
    };
    std::fs::create_dir_all(&dir).map_err(|e| {
        tracing::warn!(error = %e, "query cache folder cannot be created");
        unreadable("the server's query cache is not available")
    })?;
    sweep(
        &dir,
        ttl,
        cfg.query_cache_max_bytes
            .saturating_sub(cfg.query_cache_max_file_bytes),
    );
    let part = dir.join(format!(
        ".{}.{}.part",
        copy_name(&d.id, &d.location),
        uuid::Uuid::new_v4().simple()
    ));
    match state
        .store
        .fetch_capped(&d.location, &part, cfg.query_cache_max_file_bytes)
        .await
    {
        Ok(()) => {}
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            return Err(match e {
                RegistryError::TooLarge(_) => QueryError::DatasetUnsupportedLocation(format!(
                    "Dataset {} is larger than the {} byte limit for querying.",
                    d.id, cfg.query_cache_max_file_bytes
                )),
                RegistryError::NotFound(_) => unreadable("its file is missing"),
                other => {
                    tracing::warn!(error = %other, dataset = %d.id, "dataset file could not be copied");
                    unreadable("storage did not answer")
                }
            });
        }
    }
    // A rename is atomic, so a request that finds the copy never sees half of it. Two requests that
    // copy the same file at once both succeed; the later rename replaces the earlier, equal, copy.
    std::fs::rename(&part, &path).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        tracing::warn!(error = %e, "query cache copy cannot be put in place");
        unreadable("the server's query cache is not available")
    })?;
    Ok(path.to_string_lossy().into_owned())
}

/// `<dataset id>-<16 hex of the location's hash>.parquet`. The hash changes when the dataset's
/// location does, so a copy of an old location is never used for a new one.
fn copy_name(id: &str, location: &str) -> String {
    let digest = Sha256::digest(location.as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("{id}-{hex}.parquet")
}

fn age(path: &Path) -> Option<Duration> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    SystemTime::now().duration_since(modified).ok()
}

fn is_fresh(path: &Path, ttl: Duration) -> bool {
    age(path).is_some_and(|a| a < ttl)
}

/// Removes copies older than `ttl` and abandoned partial copies, then the oldest copies until the
/// rest fit in `budget` bytes.
fn sweep(dir: &Path, ttl: Duration, budget: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let partial = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'));
        // A partial copy older than the TTL is from a request that died.
        if age(&path).is_none_or(|a| a >= ttl) {
            let _ = std::fs::remove_file(&path);
        } else if !partial {
            kept.push((
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                meta.len(),
                path,
            ));
        }
    }
    let mut total: u64 = kept.iter().map(|(_, len, _)| len).sum();
    kept.sort();
    for (_, len, path) in kept {
        if total <= budget {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_named_from_the_dataset_and_its_location() {
        let a = copy_name("ds_1", "s3://b/one.parquet");
        assert!(a.starts_with("ds_1-") && a.ends_with(".parquet"));
        assert_ne!(a, copy_name("ds_1", "s3://b/two.parquet"));
        assert_eq!(a, copy_name("ds_1", "s3://b/one.parquet"));
    }

    #[test]
    fn the_sweep_drops_old_copies_and_then_the_oldest_over_budget() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: usize, secs_old: u64| {
            let p = dir.path().join(name);
            std::fs::write(&p, vec![0u8; bytes]).unwrap();
            let t = SystemTime::now() - Duration::from_secs(secs_old);
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(t)
                .unwrap();
        };
        write("ds_old-aa.parquet", 10, 7200);
        write("ds_a-bb.parquet", 10, 300);
        write("ds_b-cc.parquet", 10, 200);
        write("ds_c-dd.parquet", 10, 100);
        write(".ds_x-ee.parquet.part", 10, 7200);
        sweep(dir.path(), Duration::from_secs(3600), 20);
        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["ds_b-cc.parquet", "ds_c-dd.parquet"]);
    }
}
