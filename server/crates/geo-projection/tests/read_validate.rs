//! Reading and validating projection files: the fixtures pass, and each wrong file fails
//! with a specific message.

mod common;

use std::io::Cursor;

use arrow_array::{ArrayRef, Date32Array, Date64Array};
use common::*;
use geo_projection::{
    Format, Limits, detect_format, parse_period, read_join_keys, read_table, validate,
};

fn wards_ids() -> std::collections::HashSet<String> {
    read_join_keys(
        Cursor::new(fixture_bytes("nairobi_wards_sample.geoparquet")),
        "pcode",
        limits(),
    )
    .unwrap()
}

fn run_csv(text: &str, ids: &[&str]) -> Result<geo_projection::Summary, Vec<String>> {
    let table = read_table(Cursor::new(text.as_bytes().to_vec()), Format::Csv, limits())
        .map_err(|v| messages(&v))?;
    validate(&table, &known(ids)).map_err(|v| messages(&v))
}

fn run_parquet(bytes: Vec<u8>, ids: &[&str]) -> Result<geo_projection::Summary, Vec<String>> {
    let table =
        read_table(Cursor::new(bytes), Format::Parquet, limits()).map_err(|v| messages(&v))?;
    validate(&table, &known(ids)).map_err(|v| messages(&v))
}

#[test]
fn projection_fixture_registers() {
    let bytes = fixture_bytes("projection_sample.parquet");
    assert_eq!(detect_format(&bytes), Format::Parquet);
    let ids = wards_ids();
    assert_eq!(ids.len(), 12, "the wards fixture has 12 pcode values");
    let summary = run_parquet(bytes, &ids.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
    assert_eq!(summary.row_count, 432);
    assert_eq!(summary.scenarios, ["baseline", "high", "low"]);
    assert_eq!(summary.periods.first().map(String::as_str), Some("2019"));
    assert_eq!(summary.periods.last().map(String::as_str), Some("2030"));
    assert_eq!(summary.periods.len(), 12);
    // Projected rows (2025 to 2030) have an interval: 6 years x 3 scenarios x 12 wards of 432 rows.
    assert!((summary.share_with_intervals - 216.0 / 432.0).abs() < 1e-9);
    let names: Vec<&str> = summary.columns.iter().map(|c| c.name).collect();
    assert_eq!(
        names,
        [
            "feature_id",
            "period",
            "scenario",
            "value",
            "low",
            "high",
            "is_projected",
            "method"
        ]
    );
}

#[test]
fn wards_fixture_join_keys_are_read_from_the_pcode_column() {
    let ids = wards_ids();
    assert!(ids.contains("KE047001") && ids.contains("KE047012"));
}

#[test]
fn join_key_must_exist_and_be_a_string() {
    let err = read_join_keys(
        Cursor::new(fixture_bytes("nairobi_wards_sample.geoparquet")),
        "no_such_column",
        limits(),
    )
    .unwrap_err();
    expect_violation(
        &err,
        "join_key column no_such_column is not in the geometry_ref dataset",
    );
}

#[test]
fn good_csv_passes_and_small_good_parquet_passes() {
    let text = csv(&good_rows());
    let s = run_csv(&text, &["KE047001"]).unwrap();
    assert_eq!(s.row_count, 2);
    assert_eq!(s.periods, ["2024", "2025"]);
    assert_eq!(s.share_with_intervals, 0.5);
    let p = run_parquet(good_parquet(), &["KE047001"]).unwrap();
    assert_eq!(p, s);
}

#[test]
fn parquet_date32_period_is_accepted_as_a_date() {
    // 2024-01-01 and 2025-01-01 as days since the epoch.
    let period: ArrayRef = std::sync::Arc::new(Date32Array::from(vec![19723, 20089]));
    let bytes = parquet(vec![
        ("feature_id", strs(&["KE047001", "KE047001"])),
        ("period", period),
        ("scenario", strs(&["baseline", "baseline"])),
        ("value", nums(&[750.05, 780.05])),
        ("low", opt_nums(&[None, Some(741.05)])),
        ("high", opt_nums(&[None, Some(819.05)])),
        ("is_projected", bools(&[false, true])),
        ("method", strs(&["observed", "synthetic growth"])),
    ]);
    let s = run_parquet(bytes, &["KE047001"]).unwrap();
    assert_eq!(s.periods, ["2024-01-01", "2025-01-01"]);
}

#[test]
fn parquet_date64_period_is_accepted_as_a_date() {
    // 2024-01-01 and 2025-01-01 as milliseconds since the epoch.
    let period: ArrayRef = std::sync::Arc::new(Date64Array::from(vec![
        19723_i64 * 86_400_000,
        20089_i64 * 86_400_000,
    ]));
    let bytes = parquet(vec![
        ("feature_id", strs(&["KE047001", "KE047001"])),
        ("period", period),
        ("scenario", strs(&["baseline", "baseline"])),
        ("value", nums(&[750.05, 780.05])),
        ("low", opt_nums(&[None, Some(741.05)])),
        ("high", opt_nums(&[None, Some(819.05)])),
        ("is_projected", bools(&[false, true])),
        ("method", strs(&["observed", "synthetic growth"])),
    ]);
    let s = run_parquet(bytes, &["KE047001"]).unwrap();
    assert_eq!(s.periods, ["2024-01-01", "2025-01-01"]);
}

#[test]
fn parquet_period_string_that_does_not_parse_is_rejected() {
    let bytes = parquet(vec![
        ("feature_id", strs(&["KE047001", "KE047001"])),
        ("period", strs(&["2024", "2025x"])),
        ("scenario", strs(&["baseline", "baseline"])),
        ("value", nums(&[750.05, 780.05])),
        ("low", opt_nums(&[None, Some(741.05)])),
        ("high", opt_nums(&[None, Some(819.05)])),
        ("is_projected", bools(&[false, true])),
        ("method", strs(&["observed", "synthetic growth"])),
    ]);
    let err = run_parquet(bytes, &["KE047001"]).unwrap_err();
    assert_eq!(err.len(), 1);
    assert!(
        err[0].contains("row 2: period must be a date or an integer year"),
        "{err:?}"
    );
}

#[test]
fn wrong_type_parquet_column_is_rejected() {
    let bytes = parquet(vec![
        ("feature_id", strs(&["KE047001"])),
        ("period", strs(&["2025"])),
        ("scenario", strs(&["baseline"])),
        ("value", strs(&["780.05"])),
        ("low", opt_nums(&[None])),
        ("high", opt_nums(&[None])),
        ("is_projected", bools(&[true])),
        ("method", strs(&["synthetic growth"])),
    ]);
    let err = run_parquet(bytes, &["KE047001"]).unwrap_err();
    expect_violation(
        &err.iter()
            .map(|m| geo_projection::Violation::new(m.clone()))
            .collect::<Vec<_>>(),
        "column value has type Utf8; expected number",
    );
}

#[test]
fn missing_column_is_named() {
    let text =
        "feature_id,period,scenario,value,low,high,method\nKE047001,2025,baseline,780.05,,,x\n";
    let err = run_csv(text, &["KE047001"]).unwrap_err();
    assert_eq!(err, ["missing column: is_projected"]);
}

#[test]
fn wrong_type_csv_cells_are_rejected_with_the_row() {
    let text = csv(&[
        "KE047001,2024,baseline,750.05,,,false,observed",
        "KE047001,2025x,baseline,780.05,741.05,819.05,true,synthetic growth",
        "KE047001,2026,baseline,780.05,741.05,819.05,maybe,synthetic growth",
        "KE047001,2027,baseline,abc,,,true,synthetic growth",
    ]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert!(
        err.contains(&"row 2: period must be a date or an integer year, got \"2025x\"".to_string()),
        "{err:?}"
    );
    assert!(
        err.contains(&"row 3: is_projected must be true, false, 1 or 0, got \"maybe\"".to_string()),
        "{err:?}"
    );
    assert!(
        err.contains(&"row 4: value must be a number, got \"abc\"".to_string()),
        "{err:?}"
    );
}

#[test]
fn nan_and_infinite_numbers_are_rejected() {
    let text = csv(&[
        "KE047001,2024,baseline,NaN,,,false,observed",
        "KE047001,2025,baseline,inf,,,true,synthetic growth",
    ]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert!(
        err.iter()
            .any(|m| m.starts_with("row 1: value must be a finite number")),
        "{err:?}"
    );
    assert!(
        err.iter()
            .any(|m| m.starts_with("row 2: value must be a finite number")),
        "{err:?}"
    );
}

#[test]
fn empty_value_is_rejected() {
    let text = csv(&["KE047001,2024,baseline,,,,false,observed"]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert_eq!(err, ["row 1: value is empty"]);
}

#[test]
fn half_an_interval_is_rejected() {
    let text = csv(&[
        "KE047001,2024,baseline,750.05,,,false,observed",
        "KE047001,2025,baseline,780.05,741.05,,true,synthetic growth",
    ]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert_eq!(err, ["row 2: low and high must both be set or both empty"]);
}

#[test]
fn low_above_value_is_rejected() {
    let text = csv(&[
        "KE047001,2024,baseline,750.05,,,false,observed",
        "KE047001,2025,baseline,780.05,790.00,819.05,true,synthetic growth",
    ]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert_eq!(err, ["row 2: low must be <= value"]);
}

#[test]
fn value_above_high_is_rejected() {
    let text = csv(&[
        "KE047001,2024,baseline,750.05,,,false,observed",
        "KE047001,2025,baseline,780.05,741.05,770.00,true,synthetic growth",
    ]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert_eq!(err, ["row 2: value must be <= high"]);
}

#[test]
fn unknown_feature_ids_are_counted_and_the_first_twenty_named() {
    let ids: Vec<String> = (1..=25).map(|i| format!("UNK{i:03}")).collect();
    let mut rows = good_rows()
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    for id in &ids {
        rows.push(format!("{id},2025,baseline,1,,,true,m"));
    }
    let text = csv(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert_eq!(err.len(), 1, "{err:?}");
    assert!(err[0].starts_with("25 rows have a feature_id that is not in the geometry_ref dataset; first 20 unmatched IDs: UNK001, UNK002"), "{err:?}");
    assert!(err[0].ends_with("UNK020"), "{err:?}");
    assert!(!err[0].contains("UNK021"), "{err:?}");
}

#[test]
fn only_observed_rows_are_rejected() {
    let text = csv(&[
        "KE047001,2024,baseline,750.05,,,false,observed",
        "KE047001,2023,baseline,700.0,,,false,observed",
    ]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert_eq!(
        err,
        [
            "no projected rows (is_projected = true); a projection needs at least one projected period"
        ]
    );
}

#[test]
fn only_projected_rows_are_rejected() {
    let text = csv(&["KE047001,2025,baseline,780.05,741.05,819.05,true,synthetic growth"]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert!(err[0].starts_with("no observed rows"), "{err:?}");
}

#[test]
fn mixed_period_forms_are_rejected() {
    let text = csv(&[
        "KE047001,2024,baseline,750.05,,,false,observed",
        "KE047001,2025-01-01,baseline,780.05,741.05,819.05,true,synthetic growth",
    ]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert_eq!(err, ["period mixes dates and years; use one form per file"]);
}

#[test]
fn empty_file_has_no_rows() {
    let err = run_csv(&csv(&[]), &["KE047001"]).unwrap_err();
    assert_eq!(err, ["the file has no data rows"]);
}

#[test]
fn oversize_bytes_are_rejected_while_reading() {
    let text = csv(&good_rows());
    let tight = Limits {
        max_bytes: 40,
        max_rows: 100,
    };
    let err = read_table(Cursor::new(text.into_bytes()), Format::Csv, tight).unwrap_err();
    assert_eq!(messages(&err), ["the file is larger than 40 bytes"]);
}

#[test]
fn too_many_rows_are_rejected_in_csv_and_parquet() {
    let tight = Limits {
        max_bytes: 1 << 20,
        max_rows: 1,
    };
    let csv_err = read_table(
        Cursor::new(csv(&good_rows()).into_bytes()),
        Format::Csv,
        tight,
    )
    .unwrap_err();
    assert_eq!(
        messages(&csv_err),
        ["the file has more than 1 rows; the limit is 1"]
    );
    let pq_err = read_table(Cursor::new(good_parquet()), Format::Parquet, tight).unwrap_err();
    assert_eq!(
        messages(&pq_err),
        ["the file has more than 1 rows; the limit is 1"]
    );
}

#[test]
fn csv_problems_are_capped() {
    let rows: Vec<String> = (0..80)
        .map(|_| "KE047001,2025x,baseline,1,,,true,m".to_string())
        .collect();
    let text = csv(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    let err = read_table(Cursor::new(text.into_bytes()), Format::Csv, limits()).unwrap_err();
    assert_eq!(err.len(), geo_projection::MAX_VIOLATIONS);
}

#[test]
fn interval_order_is_checked_for_each_row_not_just_the_first() {
    let text = csv(&[
        "KE047001,2024,baseline,750.05,,,false,observed",
        "KE047001,2025,baseline,780.05,741.05,819.05,true,synthetic growth",
        "KE047001,2026,baseline,790.05,800.00,819.05,true,synthetic growth",
    ]);
    let err = run_csv(&text, &["KE047001"]).unwrap_err();
    assert_eq!(err, ["row 3: low must be <= value"]);
}

#[test]
fn period_forms() {
    assert!(parse_period("2025").is_some());
    assert!(parse_period("2025-01-01").is_some());
    assert!(parse_period("2024-02-29").is_some());
    assert!(
        parse_period("2025-02-29").is_none(),
        "2025 is not a leap year"
    );
    assert!(parse_period("2025-13-01").is_none());
    assert!(parse_period("2025-04-31").is_none());
    assert!(parse_period("2025-1-01").is_none());
    assert!(parse_period("25").is_none());
    assert!(parse_period("2025x").is_none());
    assert!(parse_period("").is_none());
}

#[test]
fn detect_format_uses_the_parquet_magic() {
    assert_eq!(detect_format(b"PAR1...."), Format::Parquet);
    assert_eq!(detect_format(b"feature_id,period\n"), Format::Csv);
}

#[test]
fn a_validated_table_round_trips_through_its_parquet_copy() {
    use geo_projection::{Format, detect_format, read_table};
    let csv = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../docs/projection-contract.example.csv"),
    )
    .unwrap();
    let table = read_table(std::io::Cursor::new(csv), Format::Csv, common::limits()).unwrap();
    let parquet = table.to_parquet().unwrap();
    assert_eq!(detect_format(&parquet), Format::Parquet);
    let again = read_table(
        std::io::Cursor::new(parquet),
        Format::Parquet,
        common::limits(),
    )
    .unwrap();
    assert_eq!(again.rows, table.rows);
}
