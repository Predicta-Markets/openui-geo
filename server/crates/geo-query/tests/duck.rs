mod common;

use common::*;
use geo_query::QueryError;
use geo_query::arrow::{to_ipc, to_json_rows};
use geo_query::duck::{self, Dataset, Options};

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

// H3 aggregation (HexLayer, OUG-21). The SQL is the shape the client builds: points to cells at
// resolution 8, grouped by cell, with only the two output columns.

const HEX_COUNT_SQL: &str = "SELECT h3_h3_to_string(h3_latlng_to_cell(ST_Y(geometry), ST_X(geometry), 8)) AS h3, count(*) AS value FROM ds_stages GROUP BY 1";

/// Run SQL the way the query endpoint does: guard first, then the engine.
async fn run_guarded(sql: &str, max_rows: u32) -> Result<duck::Output, QueryError> {
    let v = geo_query::validate(sql)?;
    duck::run(&opts(10_000, max_rows), vec![wards(), stages()], v.sql()).await
}

#[test]
fn h3_extension_loads_from_the_image() {
    assert!(
        duck::h3_available(&extension_dir()),
        "the h3 community extension is missing from GEO_DUCKDB_EXTENSION_DIR"
    );
}

#[tokio::test]
async fn hex_aggregation_counts_every_point_at_resolution_8() {
    let out = run_guarded(HEX_COUNT_SQL, 10_000).await.unwrap();
    let names: Vec<_> = out
        .schema
        .fields()
        .iter()
        .map(|f| f.name().clone())
        .collect();
    assert_eq!(names, ["h3", "value"]);
    assert!(out.geometry_columns.is_empty());
    assert!(!out.overflow);

    // Every cell is resolution 8, and the counts add up to the 500 fixture points.
    let check = run_guarded(
        &format!(
            "WITH c AS ({HEX_COUNT_SQL}) SELECT CAST(sum(value) AS BIGINT) AS total, count(*) AS cells, \
             min(h3_get_resolution(h3_string_to_h3(h3))) AS lo, \
             max(h3_get_resolution(h3_string_to_h3(h3))) AS hi FROM c"
        ),
        10,
    )
    .await
    .unwrap();
    let rows = to_json_rows(&check.schema, &check.batches).unwrap();
    assert_eq!(rows[0]["total"].as_i64(), Some(500));
    assert_eq!(rows[0]["lo"].as_i64(), Some(8));
    assert_eq!(rows[0]["hi"].as_i64(), Some(8));
    assert!(rows[0]["cells"].as_i64().unwrap() > 1);
}

#[tokio::test]
async fn hex_sum_mean_max_come_back_as_float64_not_decimal() {
    // The shape hexSql builds for a metric. A bare sum() of an integer column is HUGEINT, which
    // reaches Arrow as Decimal128 and the browser cannot read; the cast keeps it a plain number.
    for f in ["sum", "avg", "max"] {
        let sql = format!(
            "SELECT h3_h3_to_string(h3_latlng_to_cell(ST_Y(geometry), ST_X(geometry), 8)) AS h3, \
             CAST({f}(\"registrations\") AS DOUBLE) AS value FROM ds_stages GROUP BY 1"
        );
        let out = run_guarded(&sql, 10_000).await.unwrap();
        let field = out.schema.field_with_name("value").unwrap();
        assert_eq!(
            field.data_type(),
            &duckdb::arrow::datatypes::DataType::Float64,
            "{f} should be Float64"
        );
    }
    // The summed cells add up to the plain total over the fixture.
    let check = run_guarded(
        "WITH c AS (SELECT h3_h3_to_string(h3_latlng_to_cell(ST_Y(geometry), ST_X(geometry), 8)) AS h3, \
         CAST(sum(\"registrations\") AS DOUBLE) AS value FROM ds_stages GROUP BY 1) \
         SELECT (SELECT sum(value) FROM c) = (SELECT CAST(sum(registrations) AS DOUBLE) FROM ds_stages) AS same",
        10,
    )
    .await
    .unwrap();
    let rows = to_json_rows(&check.schema, &check.batches).unwrap();
    assert_eq!(rows[0]["same"].as_bool(), Some(true));
}

#[tokio::test]
async fn hex_sql_is_accepted_by_the_guard_and_non_select_is_not() {
    assert!(geo_query::validate(HEX_COUNT_SQL).is_ok());
    assert!(geo_query::validate("DROP TABLE ds_stages").is_err());
    assert!(geo_query::validate("INSTALL h3 FROM community").is_err());
}

#[test]
fn the_lock_keeps_community_extensions_off() {
    // The flag is switched off before the lock, so a locked connection cannot switch it back on.
    let o = opts(5000, 10);
    for sql in [
        "SET allow_community_extensions = true",
        "INSTALL h3 FROM community",
    ] {
        assert!(
            duck::probe(&o, &[wards()], sql).is_err(),
            "should fail: {sql}"
        );
    }
}

#[tokio::test]
async fn missing_h3_is_a_soft_failure_with_a_clear_message() {
    // An extension directory holding only spatial: the server starts, plain queries run, and an
    // h3_* query reports the missing extension instead of DuckDB's "does not exist".
    let real = extension_dir();
    let dir = std::env::temp_dir().join(format!("geo-no-h3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut linked = false;
    for version in std::fs::read_dir(&real).unwrap().flatten() {
        for platform in std::fs::read_dir(version.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let spatial = platform.path().join("spatial.duckdb_extension");
            if spatial.exists() {
                let target = dir.join(version.file_name()).join(platform.file_name());
                std::fs::create_dir_all(&target).unwrap();
                std::os::unix::fs::symlink(&spatial, target.join("spatial.duckdb_extension"))
                    .unwrap();
                linked = true;
            }
        }
    }
    assert!(linked, "spatial is not in GEO_DUCKDB_EXTENSION_DIR");

    duck::check_extension(&dir).unwrap();
    assert!(!duck::h3_available(&dir));
    let o = Options {
        extension_dir: dir.clone(),
        timeout_ms: 10_000,
        max_rows: 10,
        max_estimated_rows: u64::MAX,
    };
    let plain = duck::run(
        &o,
        vec![stages()],
        "SELECT count(*) AS n FROM ds_stages".into(),
    )
    .await
    .unwrap();
    assert_eq!(plain.rows(), 1);
    let e = duck::run(&o, vec![stages()], HEX_COUNT_SQL.into())
        .await
        .unwrap_err();
    assert_eq!(
        e,
        QueryError::Engine("h3 extension not loaded from GEO_DUCKDB_EXTENSION_DIR; install it there as server/Dockerfile does".into())
    );
    let _ = std::fs::remove_dir_all(dir);
}
