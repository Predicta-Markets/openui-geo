//! Parent-link roll-up of a file dataset from a finer boundary to a coarser one (OUG-32), the
//! boundary catalog fields the client reads, and the tile and row paths the layer's levels use.
//!
//! The wards and counties are the sample hierarchy (`testdata/nairobi_*_sample.geoparquet`),
//! registered through `POST /v1/boundaries` as `tests/boundaries.rs` does. The values are
//! `testdata/nairobi_wards_values_sample.parquet`: one `pop` per ward code.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::boundary::{self, BoundarySpec, CodeRow, NewBoundary};
use geo_registry::{FileStore, Kind, NewDataset, S3FileStore, S3Settings, Source};
use geo_server::app::Router;
use serde_json::{Value, json};

const BUCKET: &str = "openui-geo";

/// Sum of `pop` over the wards of each county, from the values fixture (see its README entry).
const COUNTY_A: f64 = 9300.0;
const COUNTY_B: f64 = 10500.0;

fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name)
        .canonicalize()
        .unwrap()
}

fn s3() -> S3Settings {
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is set"));
    S3Settings {
        endpoint_url: Some(var("GEO_S3_ENDPOINT_URL")),
        bucket: var("GEO_S3_BUCKET"),
        region: var("GEO_S3_REGION"),
        access_key_id: var("AWS_ACCESS_KEY_ID"),
        secret_access_key: var("AWS_SECRET_ACCESS_KEY"),
    }
}

/// The ward's county code in the sample: wards 1, 2, 5, 6, 9 and 10 sit in KE047A.
fn county_of(ward: u32) -> &'static str {
    if [1, 2, 5, 6, 9, 10].contains(&ward) {
        "KE047A"
    } else {
        "KE047B"
    }
}

struct Env {
    app: Router,
    db: TestDb,
    store: Arc<S3FileStore>,
    _scratch: tempfile::TempDir,
    derived: tempfile::TempDir,
    /// `s3://` prefix under which this test's fixtures are uploaded.
    fixtures: String,
    tag: String,
}

impl Env {
    async fn new() -> Self {
        Self::with_max_rows("5000").await
    }

    async fn with_max_rows(max_rows: &str) -> Self {
        let db = TestDb::new().await;
        let scratch = tempfile::tempdir().unwrap();
        let derived = tempfile::tempdir().unwrap();
        let settings = s3();
        let config = config_with(&[
            ("GEO_DATABASE_URL", db.url.as_str()),
            (
                "GEO_S3_ENDPOINT_URL",
                settings.endpoint_url.as_deref().unwrap(),
            ),
            ("GEO_S3_BUCKET", settings.bucket.as_str()),
            ("GEO_S3_REGION", settings.region.as_str()),
            ("AWS_ACCESS_KEY_ID", settings.access_key_id.as_str()),
            ("AWS_SECRET_ACCESS_KEY", settings.secret_access_key.as_str()),
            (
                "GEO_ALLOWED_SOURCE_PREFIXES",
                "s3://openui-geo/,http://rustfs:9000/",
            ),
            ("GEO_ALLOW_PRIVATE_SOURCES", "rustfs:9000"),
            ("GEO_SCRATCH_DIR", scratch.path().to_str().unwrap()),
            ("GEO_QUERY_DERIVED_DIR", derived.path().to_str().unwrap()),
            ("GEO_QUERY_MAX_ROWS", max_rows),
            // Tile URLs in TileJSON are built from the public URL.
            ("GEO_PUBLIC_URL", "http://geo.test"),
        ]);
        let store = Arc::new(S3FileStore::new(settings).unwrap());
        let app = router_with_pool(config, db.pool.clone(), store.clone());
        Self {
            app,
            db,
            store,
            _scratch: scratch,
            derived,
            fixtures: format!("test-fixtures/{}", unique()),
            tag: unique(),
        }
    }

    async fn fixture(&self, name: &str) -> String {
        let key = format!("{}/{name}", self.fixtures);
        self.store.put(&key, &testdata(name)).await.unwrap();
        format!("s3://{BUCKET}/{key}")
    }

    async fn send_json(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let builder = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"));
        let req = match body {
            Some(b) => builder
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let (res, bytes) = send(&self.app, req).await;
        (
            res.status(),
            if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap_or(Value::Null)
            },
        )
    }

    /// Registers the county sample (level adm2, unit `county`) with the catalog defaults.
    async fn counties(&self) -> String {
        let id = format!("bnd_ke_{}_adm2_2022", self.tag);
        let url = self.fixture("nairobi_counties_sample.geoparquet").await;
        let body = json!({
            "id": id, "level": "adm2", "vintage": "2022", "code_field": "pcode",
            "code_system": "pcode", "name_field": "county_name", "unit_label": "county",
            "source": "Test survey", "licence": "CC-BY-4.0", "url": url,
        });
        let (status, resp) = self
            .send_json("POST", "/v1/boundaries", "tok-levdex", Some(body))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{resp}");
        id
    }

    /// Registers the ward sample under the counties, with the zoom window of the OUG-32 example.
    async fn wards(&self, parent: &str) -> String {
        let id = format!("bnd_ke_{}_adm3_2022", self.tag);
        let url = self.fixture("nairobi_wards_sample.geoparquet").await;
        let body = json!({
            "id": id, "level": "adm3", "vintage": "2022", "code_field": "pcode",
            "code_system": "pcode", "name_field": "ward_name", "unit_label": "ward",
            "parent": parent, "parent_code_field": "parent_pcode",
            "source": "Test survey", "licence": "CC-BY-4.0", "url": url, "min_zoom": 8,
        });
        let (status, resp) = self
            .send_json("POST", "/v1/boundaries", "tok-levdex", Some(body))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{resp}");
        id
    }

    /// Registers the values fixture as a file dataset keyed to `boundary` (`pcode`), owned by levdex.
    async fn values(&self, boundary: &str) -> String {
        self.file_dataset(
            boundary,
            "pcode",
            testdata("nairobi_wards_values_sample.parquet"),
            json!([{"name": "pcode", "type": "varchar"}, {"name": "pop", "type": "bigint"}]),
            "levdex",
            Kind::Table,
        )
        .await
    }

    async fn file_dataset(
        &self,
        boundary: &str,
        join_key: &str,
        location: PathBuf,
        columns: Value,
        owner: &str,
        kind: Kind,
    ) -> String {
        let prefix = if kind == Kind::Projection {
            "proj"
        } else {
            "ds"
        };
        let id = format!("{prefix}_ru_{}_{}", self.tag, unique());
        geo_registry::insert(
            &self.db.pool,
            &NewDataset {
                id: id.clone(),
                kind,
                source: Source::Duckdb,
                name: "Population".into(),
                location: location.to_string_lossy().to_string(),
                geometry_ref: Some(json!({"boundary": boundary, "join_key": join_key})),
                tiles_path: None,
                crs_source: None,
                schema: json!({"columns": columns}),
                provenance: json!({}),
                owner_host: owner.into(),
                expires_at: None,
                pinned: false,
                managed: false,
                row_count: None,
                extent: None,
                stats: None,
            },
        )
        .await
        .unwrap();
        id
    }

    async fn rollup(&self, coarse: &str, body: Value) -> (StatusCode, Value) {
        self.send_json(
            "POST",
            &format!("/v1/boundaries/{coarse}/rollup"),
            "tok-levdex",
            Some(body),
        )
        .await
    }

    async fn rows(&self, sql: &str) -> Vec<Value> {
        let (status, body) = self
            .send_json(
                "POST",
                "/v1/query",
                "tok-levdex",
                Some(json!({"sql": sql, "format": "json"})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["rows"].as_array().unwrap().clone()
    }

    fn derived_files(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.derived.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }

    async fn dataset_rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM datasets")
            .fetch_one(&self.db.pool)
            .await
            .unwrap()
    }
}

/// The three-level chain of the fixture data: a province above the two counties, the wards below.
/// The fixtures have only two levels, so the top level and the counties are registered here with
/// the registry directly. The codes are the same, so the sums are the same.
async fn three_level_chain(env: &Env) -> (String, String) {
    let u = env.tag.clone();
    let province = format!("bnd_p{u}_adm1_2022");
    let counties = format!("bnd_c{u}_adm2_2022");
    let wards = format!("bnd_w{u}_adm3_2022");
    let spec = |level: &str, parent: Option<&str>, unit: &str| BoundarySpec {
        code_field: "pcode".into(),
        code_system: "pcode".into(),
        level: level.into(),
        parent: parent.map(str::to_string),
        parent_code_field: parent.map(|_| "parent_pcode".to_string()),
        vintage: "2022".into(),
        name_field: None,
        unit_label: Some(unit.into()),
        source_name: "Test survey".into(),
        licence: "CC-BY-4.0".into(),
        min_zoom: None,
        max_zoom: None,
        repaired_count: 0,
        geometry_location: None,
    };
    let dataset = |id: &str| NewDataset {
        id: id.into(),
        kind: Kind::Boundary,
        source: Source::Pmtiles,
        name: id.into(),
        location: String::new(),
        tiles_path: None,
        geometry_ref: None,
        crs_source: None,
        schema: json!({"columns": []}),
        provenance: json!({}),
        owner_host: "levdex".into(),
        expires_at: None,
        pinned: false,
        managed: true,
        row_count: None,
        extent: None,
        stats: None,
    };
    let code = |c: &str, parent: Option<&str>| CodeRow {
        code: c.into(),
        name: None,
        parent_code: parent.map(str::to_string),
    };
    boundary::insert(
        &env.db.pool,
        &NewBoundary {
            dataset: dataset(&province),
            spec: spec("adm1", None, "province"),
        },
        &[code("KE04", None)],
    )
    .await
    .unwrap();
    boundary::insert(
        &env.db.pool,
        &NewBoundary {
            dataset: dataset(&counties),
            spec: spec("adm2", Some(&province), "county"),
        },
        &[code("KE047A", Some("KE04")), code("KE047B", Some("KE04"))],
    )
    .await
    .unwrap();
    let ward_codes: Vec<CodeRow> = (1..=12)
        .map(|n| code(&format!("KE047{n:03}"), Some(county_of(n))))
        .collect();
    boundary::insert(
        &env.db.pool,
        &NewBoundary {
            dataset: dataset(&wards),
            spec: spec("adm3", Some(&counties), "ward"),
        },
        &ward_codes,
    )
    .await
    .unwrap();
    (wards, province)
}

#[tokio::test]
async fn the_catalog_lists_zoom_names_parents_and_titles_for_each_level() {
    let env = Env::new().await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;

    let (status, body) = env
        .send_json("GET", "/v1/boundaries", "tok-levdex", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let find = |id: &str| {
        body["boundaries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("{id} is listed: {body}"))
    };
    let w = find(&wards);
    assert_eq!(w["min_zoom"], 8);
    assert_eq!(w["max_zoom"], 12);
    assert_eq!(w["code_field"], "pcode");
    assert_eq!(w["name_field"], "ward_name");
    assert_eq!(w["parent"], counties.as_str());
    assert_eq!(w["vintage"], "2022");
    assert_eq!(w["level_title"], "Wards");

    let c = find(&counties);
    assert_eq!(c["min_zoom"], 0);
    assert_eq!(c["max_zoom"], 12);
    assert_eq!(c["name_field"], "county_name");
    assert!(c["parent"].is_null(), "the top level has no parent: {c}");
    assert_eq!(c["level_title"], "Counties");

    // Another host sees neither level.
    let (status, other) = env
        .send_json("GET", "/v1/boundaries", "tok-other", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = other["boundaries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b["id"].as_str())
        .collect();
    assert!(
        !ids.contains(&wards.as_str()) && !ids.contains(&counties.as_str()),
        "{other}"
    );
}

#[tokio::test]
async fn county_values_equal_the_sum_of_their_wards() {
    let env = Env::new().await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;
    let values = env.values(&wards).await;

    let (status, body) = env
        .rollup(
            &counties,
            json!({"dataset": values, "from": wards, "columns": ["pop"]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["label"], "Rolled up");
    assert_eq!(body["method"], "parent_sum");
    assert_eq!(body["from"], wards.as_str());
    assert_eq!(body["to"], counties.as_str());
    assert_eq!(body["row_count"], 2);

    let id = body["dataset_id"].as_str().unwrap();
    let rows = env
        .rows(&format!("SELECT pcode, pop FROM {id} ORDER BY pcode"))
        .await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0]["pcode"], "KE047A");
    assert_eq!(rows[0]["pop"].as_f64().unwrap(), COUNTY_A);
    assert_eq!(rows[1]["pcode"], "KE047B");
    assert_eq!(rows[1]["pop"].as_f64().unwrap(), COUNTY_B);

    // The result is keyed to the county code field, labelled as a roll-up and not as an estimate.
    let record = geo_registry::get(&env.db.pool, id).await.unwrap().unwrap();
    assert_eq!(record.geometry_ref.unwrap()["boundary"], counties.as_str());
    assert_eq!(record.provenance["rollup"], "parent_sum");
    assert_eq!(record.provenance["estimated"], false);
    assert!(
        record.provenance.get("crosswalk").is_none(),
        "no crosswalk is stored"
    );
}

#[tokio::test]
async fn a_from_that_does_not_descend_from_the_target_is_refused() {
    let env = Env::new().await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;
    let values = env.values(&wards).await;

    let (status, body) = env
        .rollup(
            &wards,
            json!({"dataset": values, "from": counties, "columns": ["pop"]}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("does not descend"),
        "{body}"
    );
}

#[tokio::test]
async fn a_dataset_not_keyed_to_from_is_refused() {
    let env = Env::new().await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;
    // Keyed to the counties, but the request says the wards.
    let at_counties = env
        .file_dataset(
            &counties,
            "pcode",
            testdata("nairobi_wards_values_sample.parquet"),
            json!([{"name": "pcode", "type": "varchar"}, {"name": "pop", "type": "bigint"}]),
            "levdex",
            Kind::Table,
        )
        .await;

    let (status, body) = env
        .rollup(
            &counties,
            json!({"dataset": at_counties, "from": wards, "columns": ["pop"]}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("keyed to"),
        "{body}"
    );
}

#[tokio::test]
async fn a_projection_is_refused_before_duckdb_runs() {
    let env = Env::new().await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;
    let projection = env
        .file_dataset(
            &wards,
            "pcode",
            testdata("nairobi_wards_values_sample.parquet"),
            json!([{"name": "feature_id", "type": "varchar"}, {"name": "pop", "type": "bigint"}]),
            "levdex",
            Kind::Projection,
        )
        .await;

    let (status, body) = env
        .rollup(
            &counties,
            json!({"dataset": projection, "from": wards, "columns": ["pop"]}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Projected"),
        "{body}"
    );
    assert!(env.derived_files().is_empty(), "nothing was written");
}

#[tokio::test]
async fn a_non_numeric_or_empty_column_list_is_refused() {
    let env = Env::new().await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;
    let values = env.values(&wards).await;

    for columns in [json!([]), json!(["pcode"])] {
        let (status, body) = env
            .rollup(
                &counties,
                json!({"dataset": values, "from": wards, "columns": columns}),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
}

#[tokio::test]
async fn unmatched_codes_refuse_the_roll_up_and_leave_no_row_or_file() {
    let env = Env::new().await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;
    // The reaggregate fixture is keyed to O1 and O2, which are not ward codes, so both rows are
    // unmatched and the roll-up would be short.
    let stray = env
        .file_dataset(
            &wards,
            "pcode",
            testdata("reaggregate_sample.parquet"),
            json!([
                {"name": "pcode", "type": "varchar"},
                {"name": "people", "type": "bigint"},
            ]),
            "levdex",
            Kind::Table,
        )
        .await;
    let before = env.dataset_rows().await;

    let (status, body) = env
        .rollup(
            &counties,
            json!({"dataset": stray, "from": wards, "columns": ["people"]}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no parent link"),
        "{body}"
    );
    assert_eq!(
        env.dataset_rows().await,
        before,
        "no dataset row is inserted"
    );
    assert!(
        env.derived_files().is_empty(),
        "the written file is removed"
    );
}

#[tokio::test]
async fn a_three_level_chain_composes_the_parent_links() {
    let env = Env::new().await;
    let (wards, province) = three_level_chain(&env).await;
    let values = env.values(&wards).await;

    let (status, body) = env
        .rollup(
            &province,
            json!({"dataset": values, "from": wards, "columns": ["pop"]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["dataset_id"].as_str().unwrap();
    let rows = env.rows(&format!("SELECT pcode, pop FROM {id}")).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["pcode"], "KE04");
    assert_eq!(rows[0]["pop"].as_f64().unwrap(), COUNTY_A + COUNTY_B);
}

#[tokio::test]
async fn a_dataset_or_boundary_of_another_host_is_not_found() {
    let env = Env::new().await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;
    let values = env.values(&wards).await;

    let (status, body) = env
        .send_json(
            "POST",
            &format!("/v1/boundaries/{counties}/rollup"),
            "tok-other",
            Some(json!({"dataset": values, "from": wards, "columns": ["pop"]})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn the_rows_request_over_the_limit_writes_no_dataset() {
    // A limit of 3 rows: the 12-ward values are over it.
    let env = Env::with_max_rows("3").await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;
    let values = env.values(&wards).await;
    let before = env.dataset_rows().await;

    let (status, body) = env
        .send_json(
            "POST",
            "/v1/query",
            "tok-levdex",
            Some(json!({
                "sql": format!("SELECT pcode, pop FROM {values}"),
                "format": "json",
                "materialize": false,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    assert_eq!(body["error"]["code"], "row_limit", "{body}");
    assert_eq!(env.dataset_rows().await, before);
    assert!(env.derived_files().is_empty());
}

#[tokio::test]
async fn every_level_has_boundary_tiles_and_the_finest_dataset_has_none() {
    let env = Env::new().await;
    let counties = env.counties().await;
    let wards = env.wards(&counties).await;
    let values = env.values(&wards).await;

    // Both boundary levels are served as TileJSON under their own IDs.
    for id in [&wards, &counties] {
        let (status, body) = env
            .send_json("GET", &format!("/v1/tiles/{id}.json"), "tok-levdex", None)
            .await;
        assert_eq!(status, StatusCode::OK, "{id}: {body}");
        assert!(body["tiles"].is_array(), "{id}: {body}");
    }

    // The finest dataset is a local table without tiles, so its own tiles fail with no_tiles.
    let (status, body) = env
        .send_json(
            "GET",
            &format!("/v1/tiles/{values}.json"),
            "tok-levdex",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    // Its rows are still readable for the client's join on the ward code.
    let rows = env
        .rows(&format!("SELECT pcode, pop FROM {values} ORDER BY pcode"))
        .await;
    assert_eq!(rows.len(), 12, "{rows:?}");
    assert_eq!(rows[0]["pcode"], "KE047001");
}
