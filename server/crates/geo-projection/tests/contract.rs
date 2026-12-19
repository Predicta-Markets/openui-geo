//! The docs and the crate agree: the JSON Schema lists the same columns, types and required
//! flags as `contract::COLUMNS`, and the example file passes validation.

mod common;

use std::io::Cursor;

use common::*;
use geo_projection::{COLUMNS, Format, read_table, validate};

fn doc(name: &str) -> String {
    std::fs::read_to_string(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../docs")
            .join(name),
    )
    .unwrap()
}

#[test]
fn json_schema_matches_the_contract_columns() {
    let schema: serde_json::Value =
        serde_json::from_str(&doc("projection-contract.schema.json")).unwrap();
    let listed = schema["x-columns"].as_array().unwrap();
    assert_eq!(listed.len(), COLUMNS.len());
    for (col, item) in COLUMNS.iter().zip(listed) {
        assert_eq!(item["name"], col.name);
        assert_eq!(item["type"], col.kind.type_name(), "type of {}", col.name);
        assert_eq!(
            item["required"], col.required,
            "required flag of {}",
            col.name
        );
    }
    let required: Vec<&str> = schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for col in COLUMNS.iter().filter(|c| c.required) {
        assert!(
            required.contains(&col.name),
            "{} is required in the schema",
            col.name
        );
    }
}

#[test]
fn example_csv_validates_with_observed_and_projected_rows() {
    let bytes = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../docs/projection-contract.example.csv"),
    )
    .unwrap();
    let table = read_table(Cursor::new(bytes), Format::Csv, limits()).unwrap();
    let summary = validate(&table, &known(&["KE047001"])).unwrap();
    assert_eq!(summary.row_count, 6);
    assert_eq!(summary.periods, ["2024", "2025"]);
    assert_eq!(summary.scenarios, ["baseline", "high", "low"]);
}

#[test]
fn contract_doc_names_every_column() {
    let text = doc("projection-contract.md");
    for col in COLUMNS.iter() {
        assert!(
            text.contains(&format!("`{}`", col.name)),
            "{} is documented",
            col.name
        );
    }
}
