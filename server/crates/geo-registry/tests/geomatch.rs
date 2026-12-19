//! Geography join store against PostGIS: create, patch, the drift between `match_rows` and the
//! join's table, the boundary guards, and expiry. Fixtures are the KE county and ward codes.
mod common;

use common::*;
use geo_registry::boundary::{self, BoundarySpec, CodeRow, NewBoundary};
use geo_registry::geomatch::matcher::{ValueCount, match_values};
use geo_registry::geomatch::store::{self, Action, NewJoin};
use geo_registry::{
    Blocker, Dataset, Kind, LoggingFileStore, NewDataset, RegistryError, Removal, Source,
};
use serde_json::json;
use sqlx::{PgPool, Row};

const WARDS: &str = "bnd_ke_adm3_2022";

fn ward_rows() -> Vec<CodeRow> {
    [
        ("KE047001", "Nairobi Central", "KE047A"),
        ("KE047002", "Embakasi North", "KE047B"),
        ("KE047003", "Langata", "KE047B"),
        ("KE047004", "Kawangware", "KE047A"),
        ("KE047005", "Westlands", "KE047A"),
        ("KE047006", "Kibera", "KE047A"),
    ]
    .iter()
    .map(|(c, n, p)| CodeRow {
        code: c.to_string(),
        name: Some(n.to_string()),
        parent_code: Some(p.to_string()),
    })
    .collect()
}

fn county_spec(level: &str, vintage: &str) -> BoundarySpec {
    BoundarySpec {
        code_field: "pcode".into(),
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

fn boundary_dataset(id: &str) -> NewDataset {
    NewDataset {
        kind: Kind::Boundary,
        source: Source::Pmtiles,
        name: format!("Boundary {id}"),
        location: format!("s3://openui-geo/boundaries/{id}.pmtiles"),
        managed: true,
        ..new_dataset(id, Kind::Boundary, "levdex")
    }
}

/// Counties KE047A and KE047B, then the wards under them.
async fn seed_boundaries(pool: &PgPool) {
    let counties = vec![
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
    ];
    boundary::insert(
        pool,
        &NewBoundary {
            dataset: boundary_dataset("bnd_ke_adm2_2022"),
            spec: BoundarySpec {
                level: "adm2".into(),
                ..county_spec("adm2", "2022")
            },
        },
        &counties,
    )
    .await
    .unwrap();
    let mut s = BoundarySpec {
        level: "adm3".into(),
        unit_label: Some("ward".into()),
        ..county_spec("adm3", "2022")
    };
    s.parent = Some("bnd_ke_adm2_2022".into());
    s.parent_code_field = Some("parent_pcode".into());
    boundary::insert(
        pool,
        &NewBoundary {
            dataset: boundary_dataset(WARDS),
            spec: s,
        },
        &ward_rows(),
    )
    .await
    .unwrap();
}

/// A registered source dataset with a `ward_name` column.
async fn source(pool: &PgPool, id: &str, expires_at: Option<&str>) -> Dataset {
    let d = NewDataset {
        schema: json!({"columns": [{"name": "ward_name", "type": "string"}]}),
        expires_at: expires_at.map(str::to_string),
        ..new_dataset(id, Kind::Table, "levdex")
    };
    geo_registry::insert(pool, &d).await.unwrap()
}

/// Match the values against the ward boundary and create the join.
async fn join_of(pool: &PgPool, src: &Dataset, values: &[(&str, i64)]) -> String {
    let names = boundary::names_of(pool, WARDS).await.unwrap();
    let counts: Vec<ValueCount> = values
        .iter()
        .map(|(v, n)| ValueCount {
            value: Some(v.to_string()),
            row_count: *n,
        })
        .collect();
    let rows = match_values(&counts, &names, None);
    store::create(
        pool,
        NewJoin {
            owner: "levdex",
            source: src,
            column: "ward_name",
            boundary: WARDS,
            join_key: "pcode",
            rows: &rows,
        },
    )
    .await
    .unwrap()
}

fn table_of(join: &str) -> String {
    store::table_of(join)
}

/// The join's table and its in-join decisions must hold exactly the same (code, value) pairs.
async fn assert_in_step(pool: &PgPool, join: &str) {
    let table = table_of(join);
    let from_table: Vec<(String, Option<String>)> = sqlx::query(&format!(
        "SELECT match_source_value, pcode FROM geo_data.{table} ORDER BY match_source_value"
    ))
    .fetch_all(pool)
    .await
    .unwrap()
    .iter()
    .map(|r| (r.get(0), r.get(1)))
    .collect();
    let from_rows: Vec<(String, Option<String>)> = sqlx::query(
        "SELECT source_value, code FROM match_rows WHERE join_id = $1 \
         AND status IN ('auto', 'accepted', 'chosen') ORDER BY source_value",
    )
    .bind(join)
    .fetch_all(pool)
    .await
    .unwrap()
    .iter()
    .map(|r| (r.get(0), r.get(1)))
    .collect();
    assert_eq!(from_table, from_rows, "geo_data drifted from match_rows");
}

async fn status_of(pool: &PgPool, join: &str, value: &str) -> String {
    sqlx::query_scalar("SELECT status FROM match_rows WHERE join_id = $1 AND source_value = $2")
        .bind(join)
        .bind(value)
        .fetch_one(pool)
        .await
        .unwrap()
}

const VALUES: &[(&str, i64)] = &[
    ("Embakasi North", 40),
    ("Embakasi Nth", 25),
    ("Kisumu Town", 12),
    ("Westlands", 9),
    ("", 3),
];

#[tokio::test]
async fn create_stores_the_decisions_and_fills_the_table_with_the_in_join_rows() {
    let db = TestDb::new().await;
    seed_boundaries(&db.pool).await;
    let src = source(&db.pool, "ds_src_create", None).await;
    let join = join_of(&db.pool, &src, VALUES).await;

    assert_eq!(status_of(&db.pool, &join, "Embakasi North").await, "auto");
    assert_eq!(
        status_of(&db.pool, &join, "Embakasi Nth").await,
        "suggested"
    );
    assert_eq!(status_of(&db.pool, &join, "Kisumu Town").await, "unmatched");
    assert_eq!(status_of(&db.pool, &join, "").await, "unmatched");

    let rec = geo_registry::get(&db.pool, &join).await.unwrap().unwrap();
    assert_eq!(rec.kind, Kind::Table);
    assert_eq!(rec.source, Source::Postgis);
    assert_eq!(rec.location, format!("geo_data.{}", table_of(&join)));
    assert_eq!(
        rec.geometry_ref,
        Some(json!({"boundary": WARDS, "join_key": "pcode"}))
    );
    assert_eq!(rec.provenance["kind"], "geo_match");
    assert_eq!(rec.owner_host, "levdex");
    assert_in_step(&db.pool, &join).await;

    let n: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM geo_data.{}",
        table_of(&join)
    ))
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        n, 2,
        "only the auto matches (Embakasi North, Westlands) are in the join"
    );
    db.drop().await;
}

#[tokio::test]
async fn every_patch_action_keeps_the_table_in_step_with_the_decisions() {
    let db = TestDb::new().await;
    seed_boundaries(&db.pool).await;
    let src = source(&db.pool, "ds_src_patch", None).await;
    let join = join_of(&db.pool, &src, VALUES).await;
    let pool = &db.pool;

    store::patch(
        pool,
        &join,
        "levdex",
        &Action::Accept {
            value: "Embakasi Nth".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(status_of(pool, &join, "Embakasi Nth").await, "accepted");
    assert_in_step(pool, &join).await;

    store::patch(
        pool,
        &join,
        "levdex",
        &Action::AcceptAllAbove { threshold: 0.8 },
    )
    .await
    .unwrap();
    assert_in_step(pool, &join).await;

    store::patch(
        pool,
        &join,
        "levdex",
        &Action::Choose {
            value: "Kisumu Town".into(),
            code: "KE047005".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(status_of(pool, &join, "Kisumu Town").await, "chosen");
    assert_in_step(pool, &join).await;

    store::patch(
        pool,
        &join,
        "levdex",
        &Action::LeaveOut {
            value: "Embakasi North".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(status_of(pool, &join, "Embakasi North").await, "left_out");
    assert_in_step(pool, &join).await;

    let rec = geo_registry::get(pool, &join).await.unwrap().unwrap();
    assert_eq!(
        rec.row_count,
        Some(3),
        "Westlands (auto), Embakasi Nth (accepted) and Kisumu Town (chosen)"
    );
    db.drop().await;
}

#[tokio::test]
async fn a_join_owner_check_hides_the_join_from_other_hosts() {
    let db = TestDb::new().await;
    seed_boundaries(&db.pool).await;
    let src = source(&db.pool, "ds_src_owner", None).await;
    let join = join_of(&db.pool, &src, VALUES).await;
    let err = store::patch(
        &db.pool,
        &join,
        "other",
        &Action::LeaveOut {
            value: "Westlands".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, RegistryError::NotFound(_)), "{err:?}");
    assert_eq!(status_of(&db.pool, &join, "Westlands").await, "auto");
    db.drop().await;
}

#[tokio::test]
async fn a_boundary_with_a_join_cannot_be_removed() {
    let db = TestDb::new().await;
    seed_boundaries(&db.pool).await;
    let src = source(&db.pool, "ds_src_ref", None).await;
    let _join = join_of(&db.pool, &src, VALUES).await;
    let r = geo_registry::remove(&db.pool, &LoggingFileStore, WARDS, false)
        .await
        .unwrap();
    assert_eq!(r, Removal::Blocked(Blocker::Referenced));
    db.drop().await;
}

#[tokio::test]
async fn a_join_key_other_than_the_boundary_code_field_is_rejected() {
    let db = TestDb::new().await;
    seed_boundaries(&db.pool).await;
    let src = source(&db.pool, "ds_src_key", None).await;
    let names = boundary::names_of(&db.pool, WARDS).await.unwrap();
    let rows = match_values(
        &[ValueCount {
            value: Some("Westlands".into()),
            row_count: 1,
        }],
        &names,
        None,
    );
    let err = store::create(
        &db.pool,
        NewJoin {
            owner: "levdex",
            source: &src,
            column: "ward_name",
            boundary: WARDS,
            join_key: "name",
            rows: &rows,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, RegistryError::Invalid(_)), "{err:?}");
    let joins = geo_registry::list(&db.pool, "levdex", Some(Kind::Table), None)
        .await
        .unwrap();
    assert!(
        joins.iter().all(|d| d.provenance["kind"] != "geo_match"),
        "a rejected join left a record"
    );
    db.drop().await;
}

#[tokio::test]
async fn removing_a_join_drops_its_table_and_rows() {
    let db = TestDb::new().await;
    seed_boundaries(&db.pool).await;
    let src = source(&db.pool, "ds_src_remove", None).await;
    let join = join_of(&db.pool, &src, VALUES).await;
    let r = geo_registry::remove(&db.pool, &LoggingFileStore, &join, false)
        .await
        .unwrap();
    assert_eq!(r, Removal::Removed);
    assert_table_gone(&db.pool, &join).await;
    db.drop().await;
}

async fn assert_table_gone(pool: &PgPool, join: &str) {
    let reg: Option<String> = sqlx::query_scalar(&format!(
        "SELECT to_regclass('geo_data.{}')::text",
        table_of(join)
    ))
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(reg.is_none(), "the join's table is still there");
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM match_rows WHERE join_id = $1")
        .bind(join)
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn purge_expired_removes_an_expired_join_with_its_table() {
    let db = TestDb::new().await;
    seed_boundaries(&db.pool).await;
    let src = source(&db.pool, "ds_src_expired", Some("2000-01-01T00:00:00Z")).await;
    let join = join_of(&db.pool, &src, VALUES).await;
    let removed = geo_registry::purge_expired(&db.pool, &LoggingFileStore)
        .await
        .unwrap();
    assert!(removed.contains(&join), "{removed:?}");
    assert_table_gone(&db.pool, &join).await;
    db.drop().await;
}
