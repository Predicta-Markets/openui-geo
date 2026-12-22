//! `POST /v1/query` with `materialize: true` and `geometry_ref`: the written table is keyed to a
//! boundary by its code column, or nothing is written.
mod common;

use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::boundary::{self, BoundarySpec, CodeRow, NewBoundary};
use geo_registry::{Kind, NewDataset, Source};
use serde_json::{Value, json};

fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// Two rows: pcode O1 and O2, people 30 and 10.
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata/reaggregate_sample.parquet")
        .canonicalize()
        .unwrap()
}

fn dataset(id: &str, owner: &str, kind: Kind, source: Source, location: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind,
        source,
        name: id.into(),
        location: location.into(),
        tiles_path: None,
        geometry_ref: None,
        crs_source: None,
        schema: json!({"columns": []}),
        provenance: json!({}),
        owner_host: owner.into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: None,
        extent: None,
        stats: None,
    }
}

struct Env {
    db: TestDb,
    app: geo_server::app::Router,
    derived: tempfile::TempDir,
    table: String,
    tag: String,
}

impl Env {
    async fn new() -> Self {
        let db = TestDb::new().await;
        let tag = unique();
        let derived = tempfile::tempdir().unwrap();
        let table = format!("ds_tbl_{tag}");
        geo_registry::insert(
            &db.pool,
            &dataset(
                &table,
                "levdex",
                Kind::Table,
                Source::Duckdb,
                fixture().to_str().unwrap(),
            ),
        )
        .await
        .unwrap();
        let app = router_with_pool(
            config_with(&[("GEO_QUERY_DERIVED_DIR", derived.path().to_str().unwrap())]),
            db.pool.clone(),
            std::sync::Arc::new(geo_registry::LoggingFileStore),
        );
        Self {
            db,
            app,
            derived,
            table,
            tag,
        }
    }

    /// A boundary with the given codes, owned by `owner`. Its code field is `pcode`.
    async fn boundary(&self, owner: &str, codes: &[&str]) -> String {
        let id = format!("bnd_{}_{}_adm1_2020", unique(), self.tag);
        let ds = NewDataset {
            managed: true,
            ..dataset(&id, owner, Kind::Boundary, Source::Pmtiles, "")
        };
        let spec = BoundarySpec {
            code_field: "pcode".into(),
            code_system: "pcode".into(),
            level: "adm1".into(),
            parent: None,
            parent_code_field: None,
            vintage: "2020".into(),
            name_field: None,
            unit_label: None,
            source_name: "Test".into(),
            licence: "CC0-1.0".into(),
            min_zoom: None,
            max_zoom: None,
            repaired_count: 0,
            geometry_location: None,
        };
        let rows: Vec<CodeRow> = codes
            .iter()
            .map(|c| CodeRow {
                code: (*c).into(),
                name: None,
                parent_code: None,
            })
            .collect();
        boundary::insert(&self.db.pool, &NewBoundary { dataset: ds, spec }, &rows)
            .await
            .unwrap();
        id
    }

    async fn run(&self, token: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/query")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let (res, bytes) = send(&self.app, req).await;
        (res.status(), json(&bytes))
    }

    fn files_written(&self) -> usize {
        std::fs::read_dir(self.derived.path())
            .map(|d| d.count())
            .unwrap_or(0)
    }

    fn select(&self, columns: &str) -> String {
        format!("SELECT {columns} FROM {}", self.table)
    }
}

fn keyed(boundary: &str, key: &str) -> Value {
    json!({"boundary": boundary, "join_key": key})
}

#[tokio::test]
async fn a_table_whose_codes_are_the_boundarys_is_registered_keyed_to_it() {
    let e = Env::new().await;
    let b = e.boundary("levdex", &["O1", "O2", "O3"]).await;
    let (status, body) = e
        .run(
            "tok-levdex",
            json!({"sql": e.select("pcode, people"), "materialize": true, "geometry_ref": keyed(&b, "pcode")}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["row_count"], 2);
    let id = body["dataset_id"].as_str().unwrap();
    let d = geo_registry::get(&e.db.pool, id).await.unwrap().unwrap();
    assert_eq!(d.kind, Kind::Table);
    assert_eq!(d.geometry_ref, Some(keyed(&b, "pcode")));
    assert_eq!(d.owner_host, "levdex");
    // Not every boundary code needs a row: O3 has none.
    e.db.drop_db().await;
}

#[tokio::test]
async fn codes_the_boundary_does_not_have_are_named_and_nothing_is_written() {
    let e = Env::new().await;
    let b = e.boundary("levdex", &["O1"]).await;
    let (status, body) = e
        .run(
            "tok-levdex",
            json!({"sql": e.select("pcode, people"), "materialize": true, "geometry_ref": keyed(&b, "pcode")}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "unknown_boundary_codes");
    assert_eq!(body["error"]["detail"]["unmatched"], 1);
    assert_eq!(body["error"]["detail"]["first"], json!(["O2"]));
    assert!(body["error"]["message"].as_str().unwrap().contains("O2"));
    assert_eq!(e.files_written(), 0, "the derived file is removed");
    e.db.drop_db().await;
}

#[tokio::test]
async fn the_key_must_be_a_result_column_and_the_boundarys_code_field() {
    let e = Env::new().await;
    let b = e.boundary("levdex", &["O1", "O2"]).await;
    // The key is not selected.
    let (status, body) = e
        .run(
            "tok-levdex",
            json!({"sql": e.select("people"), "materialize": true, "geometry_ref": keyed(&b, "pcode")}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not a column of the result")
    );
    assert_eq!(e.files_written(), 0);
    // The key is not the boundary's code field.
    let (status, body) = e
        .run(
            "tok-levdex",
            json!({"sql": e.select("pcode, people"), "materialize": true, "geometry_ref": keyed(&b, "people")}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("code field pcode")
    );
    e.db.drop_db().await;
}

#[tokio::test]
async fn another_hosts_boundary_reads_as_missing_and_a_dataset_is_not_a_boundary() {
    let e = Env::new().await;
    let theirs = e.boundary("other", &["O1", "O2"]).await;
    let (status, body) = e
        .run(
            "tok-levdex",
            json!({"sql": e.select("pcode, people"), "materialize": true, "geometry_ref": keyed(&theirs, "pcode")}),
        )
        .await;
    assert!(
        status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND,
        "{status} {body}"
    );
    assert_eq!(e.files_written(), 0);
    let (status, body) = e
        .run(
            "tok-levdex",
            json!({"sql": e.select("pcode, people"), "materialize": true, "geometry_ref": keyed(&e.table, "pcode")}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    e.db.drop_db().await;
}

#[tokio::test]
async fn geometry_ref_without_materialize_is_refused() {
    let e = Env::new().await;
    let b = e.boundary("levdex", &["O1", "O2"]).await;
    for materialize in [json!(null), json!(false)] {
        let (status, body) = e
            .run(
                "tok-levdex",
                json!({"sql": e.select("pcode, people"), "materialize": materialize, "geometry_ref": keyed(&b, "pcode")}),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("materialize: true")
        );
    }
    e.db.drop_db().await;
}
