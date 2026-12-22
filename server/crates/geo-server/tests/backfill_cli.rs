//! `geo-server backfill-boundary-geometry`, run as the binary: its pre-flight checks and its exit
//! codes. The database and S3 are this run's (PostGIS, rustfs), in a throwaway database.
mod common;

use std::path::Path;
use std::process::Output;

use common::*;
use geo_registry::boundary::{self, BoundarySpec, CodeRow, NewBoundary};
use geo_registry::{FileStore, Kind, NewDataset, S3FileStore, Source};
use serde_json::json;

fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// The geo-server binary cargo built for this run, found above the test executable (as in
/// `openapi.rs`, since `CARGO_BIN_EXE_*` is not set for this target).
fn geo_server_binary() -> std::path::PathBuf {
    let exe = std::env::current_exe().expect("the test executable's path");
    let name = format!("geo-server{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .map(|dir| dir.join(&name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("geo-server was not built above {}", exe.display()))
}

fn s3_store() -> S3FileStore {
    S3FileStore::new(geo_registry::S3Settings {
        endpoint_url: std::env::var("GEO_S3_ENDPOINT_URL").ok(),
        bucket: std::env::var("GEO_S3_BUCKET").expect("GEO_S3_BUCKET is set"),
        region: std::env::var("GEO_S3_REGION").unwrap_or_else(|_| "us-east-1".into()),
        access_key_id: std::env::var("AWS_ACCESS_KEY_ID").expect("AWS_ACCESS_KEY_ID is set"),
        secret_access_key: std::env::var("AWS_SECRET_ACCESS_KEY")
            .expect("AWS_SECRET_ACCESS_KEY is set"),
    })
    .unwrap()
}

/// Inserts a boundary with no geometry copy, as one registered before OUG-30 is. Its tiles sit
/// under `boundaries/` in the bucket. With `zones`, that file is stored as its zones object;
/// without it there is no zones object at all.
async fn legacy_boundary(db: &TestDb, id: &str, zones: Option<&Path>) {
    let store = s3_store();
    let bucket = std::env::var("GEO_S3_BUCKET").unwrap();
    let base = format!("boundaries/{id}-{}", unique());
    if let Some(file) = zones {
        store
            .put(&format!("{base}.zones.parquet"), file)
            .await
            .unwrap();
    }
    let dataset = NewDataset {
        id: id.into(),
        kind: Kind::Boundary,
        source: Source::Pmtiles,
        name: id.into(),
        location: format!("s3://{bucket}/{base}.pmtiles"),
        tiles_path: None,
        geometry_ref: None,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({"columns": []}),
        provenance: json!({}),
        owner_host: "levdex".into(),
        expires_at: None,
        pinned: false,
        managed: true,
        row_count: Some(1),
        extent: None,
        stats: None,
    };
    let spec = BoundarySpec {
        code_field: "pcode".into(),
        code_system: "pcode".into(),
        level: "adm3".into(),
        parent: None,
        parent_code_field: None,
        vintage: "2022".into(),
        name_field: None,
        unit_label: None,
        source_name: "Test survey".into(),
        licence: "CC0-1.0".into(),
        min_zoom: None,
        max_zoom: None,
        repaired_count: 0,
        geometry_location: None,
    };
    let codes = vec![CodeRow {
        code: "KE001".into(),
        name: None,
        parent_code: None,
    }];
    boundary::insert(&db.pool, &NewBoundary { dataset, spec }, &codes)
        .await
        .unwrap();
}

/// Runs `geo-server backfill-boundary-geometry` with the test database and this run's S3.
fn run_backfill(db: &TestDb, geometry_dir: &str) -> Output {
    run_backfill_without(db, geometry_dir, &[])
}

/// As [`run_backfill`], with the named environment variables left out.
fn run_backfill_without(db: &TestDb, geometry_dir: &str, without: &[&str]) -> Output {
    let mut cmd = std::process::Command::new(geo_server_binary());
    cmd.arg("backfill-boundary-geometry")
        .env("GEO_SERVER_BIND", "127.0.0.1:0")
        .env("GEO_SERVER_TOKEN", "levdex=tok-levdex")
        .env("GEO_DATABASE_URL", &db.url)
        .env("GEO_TILE_SIGNING_SECRET", "test-signing-secret")
        .env("GEO_DUCKDB_EXTENSION_DIR", extension_dir())
        .env("GEO_BOUNDARY_GEOMETRY_DIR", geometry_dir);
    for key in [
        "GEO_S3_ENDPOINT_URL",
        "GEO_S3_BUCKET",
        "GEO_S3_REGION",
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
    ] {
        if let Ok(v) = std::env::var(key) {
            cmd.env(key, v);
        }
    }
    // The child inherits this process's environment, so the excluded keys are removed explicitly.
    for key in without {
        cmd.env_remove(key);
    }
    cmd.output().expect("geo-server runs")
}

#[tokio::test]
async fn a_relative_geometry_dir_is_refused_before_any_boundary_is_read() {
    let db = TestDb::new().await;
    let id = format!("bnd_old_{}_adm3_2022", unique());
    legacy_boundary(&db, &id, None).await;

    let out = run_backfill(&db, "relative/geometry");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("must be an absolute path"), "{stderr}");
    assert!(
        out.stdout.is_empty(),
        "nothing is printed before the checks pass"
    );
    assert!(
        boundary::get(&db.pool, &id)
            .await
            .unwrap()
            .unwrap()
            .spec
            .geometry_location
            .is_none()
    );
    db.drop_db().await;
}

#[tokio::test]
async fn an_unconfigured_managed_store_is_refused_before_any_boundary_is_read() {
    let db = TestDb::new().await;
    let id = format!("bnd_old_{}_adm3_2022", unique());
    legacy_boundary(&db, &id, None).await;
    let dir = tempfile::tempdir().unwrap();

    let out = run_backfill_without(&db, dir.path().to_str().unwrap(), &["GEO_S3_BUCKET"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("managed storage is not configured"),
        "{stderr}"
    );
    assert!(
        out.stdout.is_empty(),
        "nothing is printed before the checks pass"
    );
    assert!(
        boundary::get(&db.pool, &id)
            .await
            .unwrap()
            .unwrap()
            .spec
            .geometry_location
            .is_none()
    );
    db.drop_db().await;
}

#[tokio::test]
async fn a_boundary_without_a_zones_file_is_reported_and_exits_zero() {
    let db = TestDb::new().await;
    let id = format!("bnd_old_{}_adm3_2022", unique());
    legacy_boundary(&db, &id, None).await;
    let dir = tempfile::tempdir().unwrap();

    let out = run_backfill(&db, dir.path().to_str().unwrap());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let first = stdout.lines().next().unwrap_or_default();
    assert_eq!(
        first,
        format!("geometry directory: {}", dir.path().display())
    );
    assert!(stdout.contains(&format!("{id}\tno zones file")), "{stdout}");
    assert!(stdout.contains("1 boundaries: 0 filled"), "{stdout}");
    db.drop_db().await;
}

#[tokio::test]
async fn a_boundary_that_fails_makes_the_run_exit_non_zero() {
    let db = TestDb::new().await;
    let id = format!("bnd_old_{}_adm3_2022", unique());
    let junk = tempfile::tempdir().unwrap();
    let junk_file = junk.path().join("not-parquet.parquet");
    std::fs::write(&junk_file, b"not a parquet file").unwrap();
    legacy_boundary(&db, &id, Some(&junk_file)).await;
    let dir = tempfile::tempdir().unwrap();

    let out = run_backfill(&db, dir.path().to_str().unwrap());
    assert!(!out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(&format!("{id}\tfailed: ")), "{stdout}");
    assert!(
        stdout.contains("0 filled") && stdout.contains("1 failed"),
        "{stdout}"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("could not be backfilled"), "{stderr}");
    db.drop_db().await;
}
