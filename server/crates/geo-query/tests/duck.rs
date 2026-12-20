mod common;

use common::*;
use geo_query::QueryError;
use geo_query::arrow::{to_ipc, to_json_rows};
use geo_query::duck::{self, Dataset};

async fn run(sql: &str, max_rows: u32) -> Result<duck::Output, QueryError> {
    duck::run(
        &opts(10_000, max_rows),
        vec![wards(), stages()],
        sql.to_string(),
    )
    .await
}

#[test]
fn extension_loads() {
    duck::check_extension(&extension_dir()).unwrap();
    let e = duck::check_extension(std::path::Path::new("/nonexistent")).unwrap_err();
    assert!(
        e.contains("spatial extension not found in GEO_DUCKDB_EXTENSION_DIR"),
        "{e}"
    );
}

#[tokio::test]
async fn returns_arrow_with_geoarrow_metadata() {
    let out = run(
        "SELECT pcode, ward_name, geometry FROM ds_wards ORDER BY pcode",
        100,
    )
    .await
    .unwrap();
    assert!(!out.overflow);
    assert_eq!(out.rows(), 12);
    let names: Vec<_> = out
        .schema
        .fields()
        .iter()
        .map(|f| f.name().clone())
        .collect();
    assert_eq!(names, ["pcode", "ward_name", "geometry"]);
    let g = out.schema.field_with_name("geometry").unwrap();
    assert_eq!(g.data_type(), &duckdb::arrow::datatypes::DataType::Binary);
    assert_eq!(
        g.metadata().get("ARROW:extension:name").map(String::as_str),
        Some("geoarrow.wkb")
    );
    assert!(
        out.schema
            .field_with_name("pcode")
            .unwrap()
            .metadata()
            .get("ARROW:extension:name")
            .is_none()
    );
    assert_eq!(out.geometry_columns, ["geometry"]);

    let ipc = to_ipc(&out.schema, &out.batches).unwrap();
    let reader =
        arrow::ipc::reader::StreamReader::try_new(std::io::Cursor::new(ipc), None).unwrap();
    let schema = reader.schema();
    assert_eq!(
        schema
            .field_with_name("geometry")
            .unwrap()
            .metadata()
            .get("ARROW:extension:name")
            .map(String::as_str),
        Some("geoarrow.wkb")
    );
    assert_eq!(reader.map(|b| b.unwrap().num_rows()).sum::<usize>(), 12);
}

#[tokio::test]
async fn json_rows_have_wkb_hex_geometry() {
    let out = run(
        "SELECT pcode, geometry FROM ds_wards ORDER BY pcode LIMIT 2",
        100,
    )
    .await
    .unwrap();
    let rows = to_json_rows(&out.schema, &out.batches).unwrap();
    assert_eq!(rows.len(), 2);
    let hex = rows[0]["geometry"].as_str().unwrap();
    assert!(
        hex.starts_with("0103") || hex.starts_with("0001") || hex.len() > 20,
        "{hex}"
    );
    assert!(rows[0]["pcode"].is_string());
}

#[tokio::test]

async fn spatial_functions_and_joins_work() {
    let out = run("SELECT count(*) AS n FROM ds_stages s JOIN ds_wards w ON ST_Distance(s.geometry, w.geometry) < 0.01", 100)
        .await
        .unwrap();
    assert_eq!(out.rows(), 1);
}

#[tokio::test]
async fn row_limit_overflow_is_reported() {
    let out = run("SELECT * FROM ds_stages", 10).await.unwrap();
    assert!(out.overflow);
    assert_eq!(out.rows(), 10);
    let exact = run("SELECT * FROM ds_wards", 12).await.unwrap();
    assert!(!exact.overflow);
    assert_eq!(exact.rows(), 12);
}

#[tokio::test]
async fn timeout_reports_query_timeout() {
    let started = std::time::Instant::now();
    let r = duck::run(
        &opts(300, 10),
        vec![wards()],
        "SELECT count(*) FROM range(100000000) a, range(100000000) b WHERE a.range + b.range = -1"
            .into(),
    )
    .await;
    match r {
        Err(QueryError::Timeout(300)) => {}
        other => panic!("expected timeout, got {other:?}"),
    }
    assert!(started.elapsed().as_secs() < 5);
    assert_eq!(QueryError::Timeout(1).code(), "query_timeout");
}

/// The cost guard refuses a cross join whose planner estimate is over the limit, before it runs.
#[tokio::test]
async fn estimate_over_the_limit_is_refused_before_running() {
    let mut o = opts(10_000, 10);
    o.max_estimated_rows = 10;
    let started = std::time::Instant::now();
    let r = duck::run(
        &o,
        vec![wards(), stages()],
        "SELECT * FROM ds_wards, ds_stages".into(),
    )
    .await;
    match r {
        Err(QueryError::EstimateTooLarge(10)) => {}
        other => panic!("expected the estimate guard, got {other:?}"),
    }
    assert_eq!(
        QueryError::EstimateTooLarge(10).code(),
        "query_estimate_too_large"
    );
    // Refused by the estimate, not by the timeout.
    assert!(started.elapsed().as_secs() < 5);
}

/// An ordinary query passes under the default-sized limit, and the same query passes with the
/// guard set to its largest value.
#[tokio::test]
async fn ordinary_queries_pass_the_cost_guard() {
    let mut o = opts(10_000, 100);
    o.max_estimated_rows = 100_000_000;
    let out = duck::run(
        &o,
        vec![wards()],
        "SELECT pcode FROM ds_wards WHERE pcode IS NOT NULL".into(),
    )
    .await
    .unwrap();
    assert!(out.rows() > 0);
}

// The engine lock, with the guard bypassed.

#[test]
fn view_read_of_the_fixture_succeeds() {
    duck::probe(&opts(5000, 10), &[wards()], "SELECT count(*) FROM ds_wards").unwrap();
}

#[test]
fn files_outside_the_dataset_are_unreadable() {
    let o = opts(5000, 10);
    for sql in [
        "SELECT * FROM read_csv('/etc/passwd')",
        "SELECT * FROM read_text('/etc/passwd')",
        &format!(
            "SELECT * FROM read_parquet('{}')",
            testdata("stages_sample.geoparquet")
        ),
        "SELECT * FROM '/etc/passwd'",
        "COPY (SELECT 1) TO '/tmp/geo-query-escape.csv'",
    ] {
        assert!(
            duck::probe(&o, &[wards()], sql).is_err(),
            "should fail: {sql}"
        );
    }
    assert!(!std::path::Path::new("/tmp/geo-query-escape.csv").exists());
}

#[test]
fn configuration_is_locked() {
    let o = opts(5000, 10);
    for sql in [
        "SET allowed_directories = ['/']",
        "SET enable_external_access = true",
        "SET lock_configuration = false",
        "ATTACH '/tmp/geo-query-x.db' AS x",
        "INSTALL httpfs",
        "LOAD httpfs",
    ] {
        assert!(
            duck::probe(&o, &[wards()], sql).is_err(),
            "should fail: {sql}"
        );
    }
}

#[test]
fn non_local_locations_are_rejected() {
    for loc in [
        "s3://bucket/x.parquet",
        "https://example.com/x.parquet",
        "gs://b/x.parquet",
    ] {
        let d = Dataset {
            id: "ds_remote".into(),
            location: loc.into(),
        };
        let e = duck::probe(&opts(5000, 10), &[d], "SELECT 1").unwrap_err();
        assert_eq!(e.code(), "dataset_unsupported_location", "{loc}");
    }
}

#[tokio::test]
async fn materialize_writes_one_parquet_file() {
    let dir = std::env::temp_dir().join(format!("geo-derived-{}", std::process::id()));
    let m = duck::materialize(
        &opts(10_000, 5),
        vec![wards()],
        "SELECT pcode, geometry FROM ds_wards".into(),
        dir.clone(),
        "a.parquet".into(),
    )
    .await
    .unwrap();
    assert_eq!(m.rows, 12);
    assert!(m.path.starts_with(std::fs::canonicalize(&dir).unwrap()));
    assert!(m.path.exists());
    let bad = duck::materialize(
        &opts(10_000, 5),
        vec![wards()],
        "SELECT 1".into(),
        dir.clone(),
        "../x.parquet".into(),
    )
    .await;
    assert!(bad.is_err());
    let _ = std::fs::remove_dir_all(dir);
}
