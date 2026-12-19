mod common;
use std::sync::Mutex;

use common::*;
use geo_registry::boundary::{self, BoundarySpec, CodeRow, GADM_MESSAGE, NewBoundary, brief_line};
use geo_registry::{Blocker, Dataset, FileStore, Kind, NewDataset, RegistryError, Removal, Source};
use serde_json::json;

struct Recording(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl FileStore for Recording {
    async fn remove(&self, d: &Dataset) -> Result<(), String> {
        self.0.lock().unwrap().push(d.id.clone());
        Ok(())
    }
}

fn spec(code_field: &str, vintage: &str, level: &str) -> BoundarySpec {
    BoundarySpec {
        code_field: code_field.into(),
        code_system: "pcode".into(),
        level: level.into(),
        parent: None,
        parent_code_field: None,
        vintage: vintage.into(),
        name_field: Some("name".into()),
        unit_label: None,
        source_name: "Host survey".into(),
        licence: "CC-BY-4.0".into(),
        min_zoom: None,
        max_zoom: None,
        repaired_count: 0,
        geometry_location: None,
    }
}

fn boundary_dataset(id: &str, rows: usize) -> NewDataset {
    NewDataset {
        kind: Kind::Boundary,
        source: Source::Pmtiles,
        name: format!("Boundary {id}"),
        location: format!("s3://openui-geo/boundaries/{id}.pmtiles"),
        managed: true,
        row_count: Some(rows as i64),
        ..new_dataset(id, Kind::Boundary, "levdex")
    }
}

fn counties() -> Vec<CodeRow> {
    vec![
        CodeRow {
            code: "KE047A".into(),
            name: Some("Sample county A".into()),
            parent_code: None,
        },
        CodeRow {
            code: "KE047B".into(),
            name: Some("Sample county B".into()),
            parent_code: None,
        },
    ]
}

fn wards() -> Vec<CodeRow> {
    (1..=12)
        .map(|i| CodeRow {
            code: format!("KE047{i:03}"),
            name: Some(format!("Ward {i}")),
            parent_code: Some(if i <= 6 { "KE047A" } else { "KE047B" }.into()),
        })
        .collect()
}

fn county_boundary() -> NewBoundary {
    NewBoundary {
        dataset: boundary_dataset("bnd_ke_adm2_2022", 2),
        spec: BoundarySpec {
            level: "adm2".into(),
            ..spec("pcode", "2022", "adm2")
        },
    }
}

fn ward_boundary(id: &str, vintage: &str, unit: Option<&str>, parent: Option<&str>) -> NewBoundary {
    let mut s = BoundarySpec {
        level: "adm3".into(),
        unit_label: unit.map(str::to_string),
        ..spec("pcode", vintage, "adm3")
    };
    if let Some(p) = parent {
        s.parent = Some(p.into());
        s.parent_code_field = Some("parent_pcode".into());
    }
    NewBoundary {
        dataset: boundary_dataset(id, 12),
        spec: s,
    }
}

async fn register_pair(pool: &sqlx::PgPool) {
    boundary::insert(pool, &county_boundary(), &counties())
        .await
        .unwrap();
    boundary::insert(
        pool,
        &ward_boundary(
            "bnd_ke_adm3_2022",
            "2022",
            Some("ward"),
            Some("bnd_ke_adm2_2022"),
        ),
        &wards(),
    )
    .await
    .unwrap();
}

fn invalid_message(r: Result<impl std::fmt::Debug, RegistryError>) -> String {
    match r {
        Err(RegistryError::Invalid(m)) => m,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn two_level_hierarchy_registers_and_parent_links_resolve() {
    let db = TestDb::new().await;
    register_pair(&db.pool).await;
    let ward = boundary::get(&db.pool, "bnd_ke_adm3_2022")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ward.spec.parent.as_deref(), Some("bnd_ke_adm2_2022"));
    assert_eq!(ward.spec.parent_code_field.as_deref(), Some("parent_pcode"));
    assert_eq!(ward.dataset.row_count, Some(12));
    assert_eq!(ward.dataset.kind, Kind::Boundary);
    assert_eq!(ward.dataset.source, Source::Pmtiles);
    assert!(ward.dataset.managed);
    assert_eq!(
        boundary::codes_of(&db.pool, "bnd_ke_adm3_2022")
            .await
            .unwrap()
            .len(),
        12
    );
    let ids: Vec<_> = boundary::list(&db.pool, "levdex")
        .await
        .unwrap()
        .into_iter()
        .map(|b| b.dataset.id)
        .collect();
    assert_eq!(ids, ["bnd_ke_adm2_2022", "bnd_ke_adm3_2022"]);
    assert!(
        boundary::list(&db.pool, "someone-else")
            .await
            .unwrap()
            .is_empty()
    );
    db.drop().await;
}

#[tokio::test]
async fn brief_line_with_and_without_unit_label() {
    let db = TestDb::new().await;
    register_pair(&db.pool).await;
    let with = boundary::get(&db.pool, "bnd_ke_adm3_2022")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        brief_line(&with),
        "bnd_ke_adm3_2022: 12 wards, code=pcode, parent=bnd_ke_adm2_2022"
    );
    // Same codes in a second vintage: accepted, and the brief falls back to "units".
    boundary::insert(
        &db.pool,
        &ward_boundary("bnd_ke_adm3_2019", "2019", None, Some("bnd_ke_adm2_2022")),
        &wards(),
    )
    .await
    .unwrap();
    let without = boundary::get(&db.pool, "bnd_ke_adm3_2019")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        brief_line(&without),
        "bnd_ke_adm3_2019: 12 units, code=pcode, parent=bnd_ke_adm2_2022"
    );
    let mut big = with.clone();
    big.dataset.row_count = Some(1450);
    assert_eq!(
        brief_line(&big),
        "bnd_ke_adm3_2022: 1,450 wards, code=pcode, parent=bnd_ke_adm2_2022"
    );
    let mut top = with.clone();
    top.spec.parent = None;
    top.dataset.row_count = Some(1);
    top.spec.unit_label = None;
    assert_eq!(
        brief_line(&top),
        "bnd_ke_adm3_2022: 1 unit, code=pcode, parent=none"
    );
    db.drop().await;
}

#[test]
fn gadm_is_refused_in_every_spelling_and_a_missing_licence_says_so() {
    for spelling in [
        "GADM",
        "gadm.org",
        "G-A-D-M",
        "gadm .org",
        "Gadm",
        "  g.a.d.m  ",
    ] {
        for (source, licence) in [(spelling, "CC-BY-4.0"), ("OCHA", spelling)] {
            match boundary::reject_licence(source, licence) {
                Err(RegistryError::Invalid(m)) => {
                    assert_eq!(m, GADM_MESSAGE, "{source} / {licence}")
                }
                other => panic!("{source} / {licence} should be refused, got {other:?}"),
            }
        }
    }
    // An empty licence gives its own message, not the GADM one.
    let m = invalid_message(boundary::reject_licence("OCHA COD-AB", "   "));
    assert!(m.starts_with("licence is required"), "{m}");
    assert_ne!(m, GADM_MESSAGE);
    // A GADM source with no licence still gets the GADM message.
    assert_eq!(
        invalid_message(boundary::reject_licence("GADM", "")),
        GADM_MESSAGE
    );
    assert!(boundary::reject_licence("OCHA COD-AB", "CC-BY-4.0").is_ok());
}

#[tokio::test]
async fn gadm_and_missing_licence_are_refused_at_registration() {
    let db = TestDb::new().await;
    let mut nb = county_boundary();
    nb.spec.source_name = "GADM 4.1".into();
    assert_eq!(
        invalid_message(boundary::insert(&db.pool, &nb, &counties()).await),
        GADM_MESSAGE
    );
    let mut nb = county_boundary();
    nb.spec.licence = String::new();
    let m = invalid_message(boundary::insert(&db.pool, &nb, &counties()).await);
    assert!(m.starts_with("licence is required"), "{m}");
    assert!(boundary::list(&db.pool, "levdex").await.unwrap().is_empty());
    db.drop().await;
}

#[tokio::test]
async fn duplicate_id_is_a_conflict_and_duplicate_codes_are_refused() {
    let db = TestDb::new().await;
    register_pair(&db.pool).await;
    let again = boundary::insert(&db.pool, &county_boundary(), &counties()).await;
    assert!(
        matches!(again, Err(RegistryError::Conflict(_))),
        "{again:?}"
    );

    let mut dup = wards();
    dup.push(dup[0].clone());
    let m = invalid_message(
        boundary::insert(
            &db.pool,
            &ward_boundary("bnd_ke_adm3_2023", "2023", None, Some("bnd_ke_adm2_2022")),
            &dup,
        )
        .await,
    );
    assert!(
        m.contains("KE047001") && m.contains("more than once"),
        "{m}"
    );
    db.drop().await;
}

#[tokio::test]
async fn unresolved_parent_code_is_refused_and_named() {
    let db = TestDb::new().await;
    boundary::insert(&db.pool, &county_boundary(), &counties())
        .await
        .unwrap();
    let mut bad = wards();
    bad[3].parent_code = Some("KE047Z".into());
    let m = invalid_message(
        boundary::insert(
            &db.pool,
            &ward_boundary("bnd_ke_adm3_2022", "2022", None, Some("bnd_ke_adm2_2022")),
            &bad,
        )
        .await,
    );
    assert!(m.contains("KE047Z") && m.contains("do not resolve"), "{m}");
    let missing_parent = boundary::insert(
        &db.pool,
        &ward_boundary("bnd_ke_adm3_2022", "2022", None, Some("bnd_nope_2022")),
        &wards(),
    )
    .await;
    assert!(matches!(missing_parent, Err(RegistryError::NotFound(_))));
    db.drop().await;
}

#[tokio::test]
async fn parent_with_children_cannot_be_deleted_and_no_file_is_removed() {
    let db = TestDb::new().await;
    register_pair(&db.pool).await;
    // The database refuses the raw delete too (ON DELETE RESTRICT).
    let raw = sqlx::query("DELETE FROM datasets WHERE id = 'bnd_ke_adm2_2022'")
        .execute(&db.pool)
        .await;
    assert!(raw.is_err());
    let store = Recording(Mutex::new(vec![]));
    let out = geo_registry::remove(&db.pool, &store, "bnd_ke_adm2_2022", false)
        .await
        .unwrap();
    assert_eq!(out, Removal::Blocked(Blocker::Children));
    assert!(store.0.lock().unwrap().is_empty());
    assert!(
        boundary::get(&db.pool, "bnd_ke_adm2_2022")
            .await
            .unwrap()
            .is_some()
    );
    db.drop().await;
}

#[tokio::test]
async fn referenced_boundary_cannot_be_deleted_until_the_reference_is_gone() {
    let db = TestDb::new().await;
    register_pair(&db.pool).await;
    let table = table_with(
        "ds_ward_table",
        "levdex",
        Some(json!({"boundary": "bnd_ke_adm3_2022", "join_key": "pcode"})),
        &["pcode"],
    );
    geo_registry::insert(&db.pool, &table).await.unwrap();
    let mut conn = db.pool.acquire().await.unwrap();
    assert_eq!(
        boundary::referenced_by(&mut conn, "bnd_ke_adm3_2022")
            .await
            .unwrap(),
        ["ds_ward_table"]
    );
    drop(conn);

    let store = Recording(Mutex::new(vec![]));
    assert_eq!(
        geo_registry::remove(&db.pool, &store, "bnd_ke_adm3_2022", false)
            .await
            .unwrap(),
        Removal::Blocked(Blocker::Referenced)
    );
    assert!(store.0.lock().unwrap().is_empty());

    assert!(
        geo_registry::delete(&db.pool, "ds_ward_table")
            .await
            .unwrap()
    );
    assert_eq!(
        geo_registry::remove(&db.pool, &store, "bnd_ke_adm3_2022", false)
            .await
            .unwrap(),
        Removal::Removed
    );
    assert_eq!(*store.0.lock().unwrap(), ["bnd_ke_adm3_2022"]);
    assert!(
        boundary::get(&db.pool, "bnd_ke_adm3_2022")
            .await
            .unwrap()
            .is_none()
    );
    db.drop().await;
}

#[tokio::test]
async fn purge_skips_boundaries_and_still_removes_expired_datasets() {
    let db = TestDb::new().await;
    register_pair(&db.pool).await;
    let mut old = new_dataset("ds_old", Kind::Vector, "levdex");
    old.expires_at = Some("2020-01-01T00:00:00Z".into());
    geo_registry::insert(&db.pool, &old).await.unwrap();
    assert!(
        !geo_registry::expired_ids(&db.pool)
            .await
            .unwrap()
            .iter()
            .any(|id| id.starts_with("bnd_"))
    );
    let store = Recording(Mutex::new(vec![]));
    let removed = geo_registry::purge_expired(&db.pool, &store).await.unwrap();
    assert_eq!(removed, ["ds_old"]);
    assert!(store.0.lock().unwrap().is_empty());
    assert_eq!(boundary::list(&db.pool, "levdex").await.unwrap().len(), 2);
    db.drop().await;
}

#[tokio::test]
async fn bad_metadata_is_refused_before_any_write() {
    let db = TestDb::new().await;
    // Bad metadata never reaches the database.
    let cases: Vec<(BoundarySpecEdit, &str)> = vec![
        (|s| s.level = "adm9".into(), "level must be"),
        (|s| s.code_system = "zip".into(), "code_system must be"),
        (
            |s| s.unit_label = Some("ward2".into()),
            "unit_label must be",
        ),
        (
            |s| {
                s.min_zoom = Some(9);
                s.max_zoom = Some(3)
            },
            "zoom must be",
        ),
        (
            |s| s.parent_code_field = None,
            "parent_code_field is required",
        ),
    ];
    for (edit, want) in cases {
        let mut nb = ward_boundary("bnd_ke_adm3_2022", "2022", None, Some("bnd_ke_adm2_2022"));
        edit(&mut nb.spec);
        let m = invalid_message(boundary::insert(&db.pool, &nb, &wards()).await);
        assert!(m.contains(want), "{m} should contain {want}");
    }
    let mut nb = county_boundary();
    nb.dataset.id = "bnd_ke_adm2".into();
    let m = invalid_message(boundary::insert(&db.pool, &nb, &counties()).await);
    assert!(m.contains("_2022"), "{m}");
    let mut nb = county_boundary();
    nb.spec.vintage = "2022-q1".into();
    let m = invalid_message(boundary::insert(&db.pool, &nb, &counties()).await);
    assert!(m.contains("vintage"), "{m}");
    db.drop().await;
}

type BoundarySpecEdit = fn(&mut BoundarySpec);

fn table_with(
    id: &str,
    owner: &str,
    geometry_ref: Option<serde_json::Value>,
    columns: &[&str],
) -> NewDataset {
    NewDataset {
        geometry_ref,
        schema: json!({"columns": columns.iter().map(|c| json!({"name": c, "type": "string"})).collect::<Vec<_>>()}),
        ..new_dataset(id, Kind::Table, owner)
    }
}

#[tokio::test]
async fn geometry_ref_join_is_checked_at_registration() {
    let db = TestDb::new().await;
    register_pair(&db.pool).await;
    let wards_ref = |key: &str| Some(json!({"boundary": "bnd_ke_adm3_2022", "join_key": key}));

    // A valid join: the key is the boundary's code field and a column of the dataset.
    geo_registry::insert(
        &db.pool,
        &table_with("ds_ok", "levdex", wards_ref("pcode"), &["pcode", "value"]),
    )
    .await
    .unwrap();
    // No geometry_ref: nothing to check, even with no boundary at all.
    geo_registry::insert(&db.pool, &table_with("ds_plain", "levdex", None, &["x"]))
        .await
        .unwrap();

    // A key that is not the boundary's code field.
    let m = invalid_message(
        geo_registry::insert(
            &db.pool,
            &table_with(
                "ds_bad_key",
                "levdex",
                wards_ref("ward_name"),
                &["ward_name", "pcode"],
            ),
        )
        .await,
    );
    assert!(
        m.contains("join_key must be the boundary's code field pcode"),
        "{m}"
    );

    // The key column is missing from the dataset's schema.
    let m = invalid_message(
        geo_registry::insert(
            &db.pool,
            &table_with("ds_no_col", "levdex", wards_ref("pcode"), &["value"]),
        )
        .await,
    );
    assert!(m.contains("is not a column of the dataset"), "{m}");

    // An unknown boundary.
    let unknown = Some(json!({"boundary": "bnd_nope_2022", "join_key": "pcode"}));
    let r = geo_registry::insert(
        &db.pool,
        &table_with("ds_unknown", "levdex", unknown, &["pcode"]),
    )
    .await;
    assert!(
        matches!(r, Err(RegistryError::NotFound(ref m)) if m == "no such boundary"),
        "{r:?}"
    );

    // A boundary another host owns and has not granted: the same answer as unknown.
    let mut theirs = ward_boundary("bnd_other_2022", "2022", None, None);
    theirs.dataset.owner_host = "other".into();
    boundary::insert(&db.pool, &theirs, &wards()).await.unwrap();
    let mut hidden = table_with(
        "ds_hidden",
        "levdex",
        Some(json!({"boundary": "bnd_other_2022", "join_key": "pcode"})),
        &["pcode"],
    );
    hidden.owner_host = "levdex".into();
    let r = geo_registry::insert(&db.pool, &hidden).await;
    assert!(
        matches!(r, Err(RegistryError::NotFound(ref m)) if m == "no such boundary"),
        "{r:?}"
    );
    // Granted, it is visible.
    geo_registry::grant(&db.pool, "bnd_other_2022", "levdex")
        .await
        .unwrap();
    geo_registry::insert(&db.pool, &hidden).await.unwrap();

    // A malformed geometry_ref.
    let m = invalid_message(
        geo_registry::insert(
            &db.pool,
            &table_with(
                "ds_shape",
                "levdex",
                Some(json!({"boundary": 5})),
                &["pcode"],
            ),
        )
        .await,
    );
    assert!(m.starts_with("geometry_ref must be"), "{m}");
    db.drop().await;
}
