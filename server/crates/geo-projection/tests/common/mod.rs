#![allow(dead_code)]
//! Helpers that build small Parquet and CSV files in memory. No test touches the network.

use std::path::PathBuf;
use std::sync::Arc;

use arrow_array::{ArrayRef, BooleanArray, Float64Array, RecordBatch, StringArray};
use arrow_schema::{Field, Schema};
use geo_projection::{Limits, Violation};
use parquet::arrow::ArrowWriter;

pub fn limits() -> Limits {
    Limits {
        max_bytes: 64 * 1024 * 1024,
        max_rows: 100_000,
    }
}

/// `testdata/` at the repository root.
pub fn testdata(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name)
}

pub fn fixture_bytes(name: &str) -> Vec<u8> {
    std::fs::read(testdata(name)).unwrap()
}

pub fn messages(v: &[Violation]) -> Vec<String> {
    v.iter().map(|x| x.0.clone()).collect()
}

/// Assert that one violation contains `needle`, and return it.
pub fn expect_violation(v: &[Violation], needle: &str) {
    let all = messages(v);
    assert!(
        all.iter().any(|m| m.contains(needle)),
        "no violation containing {needle:?} in {all:#?}"
    );
}

/// A CSV file with the contract header and the given data rows.
pub fn csv(rows: &[&str]) -> String {
    let mut s = String::from("feature_id,period,scenario,value,low,high,is_projected,method\n");
    for r in rows {
        s.push_str(r);
        s.push('\n');
    }
    s
}

/// A small valid file: one feature, one observed and one projected row.
pub fn good_rows() -> Vec<&'static str> {
    vec![
        "KE047001,2024,baseline,750.05,,,false,observed",
        "KE047001,2025,baseline,780.05,741.05,819.05,true,synthetic growth",
    ]
}

pub fn known(ids: &[&str]) -> std::collections::HashSet<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

/// Write a Parquet file from named columns, in the order given.
pub fn parquet(columns: Vec<(&str, ArrayRef)>) -> Vec<u8> {
    let fields: Vec<Field> = columns
        .iter()
        .map(|(n, a)| Field::new(*n, a.data_type().clone(), true))
        .collect();
    let arrays: Vec<ArrayRef> = columns.into_iter().map(|(_, a)| a).collect();
    let schema = Arc::new(Schema::new(fields));
    let batch = RecordBatch::try_new(schema.clone(), arrays).unwrap();
    let mut out = Vec::new();
    let mut w = ArrowWriter::try_new(&mut out, schema, None).unwrap();
    w.write(&batch).unwrap();
    w.close().unwrap();
    out
}

pub fn strs(v: &[&str]) -> ArrayRef {
    Arc::new(StringArray::from(v.to_vec()))
}

pub fn opt_nums(v: &[Option<f64>]) -> ArrayRef {
    Arc::new(Float64Array::from(v.to_vec()))
}

pub fn nums(v: &[f64]) -> ArrayRef {
    Arc::new(Float64Array::from(v.to_vec()))
}

pub fn bools(v: &[bool]) -> ArrayRef {
    Arc::new(BooleanArray::from(v.to_vec()))
}

/// The same two-row good file as [`good_rows`], as Parquet with a string period.
pub fn good_parquet() -> Vec<u8> {
    parquet(vec![
        ("feature_id", strs(&["KE047001", "KE047001"])),
        ("period", strs(&["2024", "2025"])),
        ("scenario", strs(&["baseline", "baseline"])),
        ("value", nums(&[750.05, 780.05])),
        ("low", opt_nums(&[None, Some(741.05)])),
        ("high", opt_nums(&[None, Some(819.05)])),
        ("is_projected", bools(&[false, true])),
        ("method", strs(&["observed", "synthetic growth"])),
    ])
}
