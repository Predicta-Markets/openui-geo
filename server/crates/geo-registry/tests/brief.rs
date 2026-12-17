mod common;
use common::*;
use geo_registry::brief::{self, SHORT_MAX_CHARS};
use geo_registry::{Dataset, Kind};
use serde_json::json;

async fn stored(d: geo_registry::NewDataset) -> (TestDb, Dataset) {
    let db = TestDb::new().await;
    let d = geo_registry::insert(&db.pool, &d).await.unwrap();
    (db, d)
}

#[tokio::test]
async fn wards_short_brief_is_under_300_chars_and_has_no_rows() {
    let (db, d) = stored(wards("levdex")).await;
    let s = brief::short(&d);
    assert!(s.chars().count() < SHORT_MAX_CHARS, "{s}");
    assert!(!s.contains('\n'));
    assert!(s.contains("Nairobi wards") && s.contains("vector") && s.contains("12 rows"));
    assert!(s.contains("pcode (string)"));
    assert!(!s.contains("geometry"));
    for i in 1..=12 {
        assert!(!s.contains(&format!("KE047{i:02}")), "{s}");
        assert!(!s.contains(&format!("Ward Name {i}")), "{s}");
    }
    db.drop().await;
}

#[tokio::test]
async fn full_brief_has_samples_and_numeric_stats_only() {
    let mut n = wards("levdex");
    n.schema = json!({"columns": [
        {"name": "ward_name", "type": "string"},
        {"name": "population", "type": "bigint", "unit": "people"},
        {"name": "area", "type": "double", "unit": "km2"}
    ]});
    n.stats = Some(json!({
        "samples": (1..=12).map(|i| json!({"ward_name": format!("W{i}")})).collect::<Vec<_>>(),
        "columns": {
            "population": {"min": 1, "max": 9, "mean": 4.5},
            "area": {"min": 0.1, "max": 2.0, "mean": 1.0},
            "ward_name": {"min": "a", "max": "z", "mean": null}
        }
    }));
    let (db, d) = stored(n).await;
    let f = brief::full(&d);
    assert!((5..=10).contains(&f.samples.len()), "{}", f.samples.len());
    let keys: Vec<_> = f.stats.keys().cloned().collect();
    assert_eq!(keys, ["area", "population"]);
    assert_eq!(f.schema["columns"].as_array().unwrap().len(), 3);
    db.drop().await;
}

#[tokio::test]
async fn many_columns_still_under_300_chars() {
    let cols: Vec<_> = (0..80)
        .map(|i| json!({"name": format!("a_rather_long_column_name_{i}"), "type": "double precision", "unit": "people per km2"}))
        .collect();
    let mut n = new_dataset("ds_wide", Kind::Table, "levdex");
    n.name = "A".repeat(200);
    n.schema = json!({"columns": cols});
    n.row_count = Some(1_000_000);
    n.extent = Some(vec![-180.0, -90.0, 180.0, 90.0]);
    let (db, d) = stored(n).await;
    let s = brief::short(&d);
    assert!(
        s.chars().count() <= SHORT_MAX_CHARS,
        "{} {s}",
        s.chars().count()
    );
    assert!(s.contains("more"));
    db.drop().await;
}

#[tokio::test]
async fn missing_fields_are_omitted() {
    let (db, d) = stored(new_dataset("ds_bare", Kind::Raster, "levdex")).await;
    let s = brief::short(&d);
    assert!(!s.contains("rows") && !s.contains("extent"), "{s}");
    let f = brief::full(&d);
    assert!(f.samples.is_empty() && f.stats.is_empty());
    db.drop().await;
}
