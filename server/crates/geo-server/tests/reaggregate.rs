mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{Kind, NewDataset, S3FileStore, S3Settings, Source};
use geo_server::app::Router;
use serde_json::{Value, json};

fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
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

/// The Parquet fixture: pcode O1 and O2 with people 30 and 10 and rates 0.2 and 0.5.
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata/reaggregate_sample.parquet")
        .canonicalize()
        .unwrap()
}

struct Env {
    app: Router,
    db: TestDb,
    _scratch: tempfile::TempDir,
    _derived: tempfile::TempDir,
    tag: String,
}

impl Env {
    async fn new() -> Self {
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
            ("GEO_SCRATCH_DIR", scratch.path().to_str().unwrap()),
            ("GEO_QUERY_DERIVED_DIR", derived.path().to_str().unwrap()),
        ]);
        let store = Arc::new(S3FileStore::new(settings).unwrap());
        let app = router_with_pool(config, db.pool.clone(), store);
        Self {
            app,
            db,
            _scratch: scratch,
            _derived: derived,
            tag: unique(),
        }
    }

    async fn boundary(&self, name: &str, squares: &[(&str, f64, f64)]) -> String {
        self.boundary_with(name, "pcode", squares).await
    }

    /// A boundary of unit squares whose codes are in `code_field`.
    async fn boundary_with(
        &self,
        name: &str,
        code_field: &str,
        squares: &[(&str, f64, f64)],
    ) -> String {
        let id = format!("bnd_{name}_{}_2020", self.tag);
        let feats: Vec<Value> = squares
            .iter()
            .map(|(code, x0, x1)| {
                json!({"type": "Feature", "properties": {code_field: code},
                    "geometry": {"type": "Polygon", "coordinates": [[
                        [x0, 0.0], [x1, 0.0], [x1, 1.0], [x0, 1.0], [x0, 0.0]]]}})
            })
            .collect();
        let file = json!({"type": "FeatureCollection", "features": feats}).to_string();
        let fields = [
            ("id", id.as_str()),
            ("level", "adm3"),
            ("vintage", "2020"),
            ("code_field", code_field),
            ("code_system", "pcode"),
            ("source", "Test"),
            ("licence", "CC-BY-4.0"),
        ];
        let (ct, body) = multipart(&fields, Some(("units.geojson", file.as_bytes())));
        let (res, bytes) = send(&self.app, post("/v1/boundaries", "tok-levdex", ct, body)).await;
        assert_eq!(
            res.status(),
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        id
    }

    /// The Pair A boundaries: old O1 [0,3], O2 [3,4]; new N1 [0,2], N2 [2,4].
    async fn pair_a(&self) -> (String, String) {
        let from = self
            .boundary("old", &[("O1", 0.0, 3.0), ("O2", 3.0, 4.0)])
            .await;
        let to = self
            .boundary("new", &[("N1", 0.0, 2.0), ("N2", 2.0, 4.0)])
            .await;
        (from, to)
    }

    /// Registers the fixture as a file dataset keyed to `boundary`, owned by levdex.
    async fn dataset(&self, boundary: &str, source: Source, location: &str) -> String {
        let id = format!("ds_rg_{}_{}", self.tag, unique());
        geo_registry::insert(
            &self.db.pool,
            &NewDataset {
                id: id.clone(),
                kind: Kind::Table,
                source,
                name: "Counts".into(),
                location: location.into(),
                geometry_ref: Some(json!({"boundary": boundary, "join_key": "pcode"})),
                tiles_path: None,
                crs_source: None,
                schema: json!({"columns": [
                    {"name": "pcode", "type": "varchar"},
                    {"name": "people", "type": "bigint"},
                    {"name": "rate", "type": "double"},
                    {"name": "label", "type": "varchar"},
                ]}),
                provenance: json!({}),
                owner_host: "levdex".into(),
                expires_at: None,
                pinned: false,
                managed: false,
                row_count: Some(2),
                extent: None,
                stats: None,
            },
        )
        .await
        .unwrap();
        id
    }

    async fn file_dataset(&self, boundary: &str) -> String {
        self.dataset(boundary, Source::Duckdb, fixture().to_str().unwrap())
            .await
    }

    async fn crosswalk_file(&self, from: &str, to: &str, csv: &str) -> String {
        let fields = [("from", from), ("to", to), ("weights", "custom")];
        let (ct, body) = multipart(&fields, Some(("w.csv", csv.as_bytes())));
        let (res, bytes) = send(&self.app, post("/v1/crosswalks", "tok-levdex", ct, body)).await;
        assert_eq!(
            res.status(),
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        json(&bytes)["id"].as_str().unwrap().to_string()
    }

    async fn reaggregate(&self, body: Value) -> (StatusCode, Value) {
        self.post_json("/v1/geographies/reaggregate", body).await
    }

    async fn post_json(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method("POST")
            .uri(path)
            .header("authorization", "Bearer tok-levdex")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let (res, bytes) = send(&self.app, req).await;
        (
            res.status(),
            if bytes.is_empty() {
                Value::Null
            } else {
                json(&bytes)
            },
        )
    }

    /// The rows of a result dataset, read back through the guarded query endpoint.
    async fn rows(&self, dataset_id: &str, columns: &str) -> Vec<Value> {
        self.rows_by(dataset_id, columns, "pcode").await
    }

    async fn rows_by(&self, dataset_id: &str, columns: &str, order: &str) -> Vec<Value> {
        let sql = format!("SELECT {columns} FROM {dataset_id} ORDER BY {order}");
        let req = Request::builder()
            .method("POST")
            .uri("/v1/query")
            .header("authorization", "Bearer tok-levdex")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"sql": sql, "format": "json"}).to_string(),
            ))
            .unwrap();
        let (res, bytes) = send(&self.app, req).await;
        assert_eq!(
            res.status(),
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        json(&bytes)["rows"].as_array().unwrap().clone()
    }
}

fn post(path: &str, token: &str, content_type: String, body: Vec<u8>) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", content_type)
        .body(Body::from(body))
        .unwrap()
}

fn multipart(fields: &[(&str, &str)], file: Option<(&str, &[u8])>) -> (String, Vec<u8>) {
    let b = "oug31-reaggregate-boundary";
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend(
            format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    if let Some((name, bytes)) = file {
        body.extend(format!("--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend(format!("--{b}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={b}"), body)
}

fn close(got: f64, want: f64) -> bool {
    (got - want).abs() <= 1e-6 * want.abs().max(1e-12)
}

fn num(row: &Value, col: &str) -> f64 {
    row[col]
        .as_f64()
        .unwrap_or_else(|| panic!("{col} is not a number in {row}"))
}

const EXACT: &str =
    "from_code,to_code,weight\nO1,N1,0.666666666666667\nO1,N2,0.333333333333333\nO2,N2,1\n";

#[tokio::test]
async fn sum_of_counts_preserves_the_total_through_a_file_crosswalk() {
    let env = Env::new().await;
    let (from, to) = env.pair_a().await;
    let ds = env.file_dataset(&from).await;
    let cw = env.crosswalk_file(&from, &to, EXACT).await;
    let (status, body) = env.reaggregate(json!({"dataset": ds, "from": from, "to": to, "crosswalk": cw, "method": "sum", "columns": ["people"]})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["estimated"], true);
    assert_eq!(body["label"], "Estimated (custom weights)");
    assert_eq!(body["unmatched"], 0);
    let rows = env
        .rows(body["dataset_id"].as_str().unwrap(), "pcode, people")
        .await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    // The same rows keyed by target: N1 = 30 * 2/3 = 20, N2 = 30 * 1/3 + 10 = 20.
    assert!(close(num(&rows[0], "people"), 20.0), "{rows:?}");
    assert!(close(num(&rows[1], "people"), 20.0), "{rows:?}");
    let total: f64 = rows.iter().map(|r| num(r, "people")).sum();
    assert!(close(total, 40.0), "{total}");
    assert!(body["uncovered"]["people"].as_f64().unwrap().abs() < 1e-6);
    env.db.drop_db().await;
}

#[tokio::test]
async fn mean_of_rates_is_the_area_weighted_mean_not_a_sum() {
    let env = Env::new().await;
    let (from, to) = env.pair_a().await;
    let ds = env.file_dataset(&from).await;
    // No crosswalk named: the area crosswalk for the pair is computed.
    let (status, body) = env
        .reaggregate(
            json!({"dataset": ds, "from": from, "to": to, "method": "mean", "columns": ["rate"]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["label"], "Estimated (area-weighted)");
    let rows = env
        .rows(body["dataset_id"].as_str().unwrap(), "pcode, rate")
        .await;
    // N1 is covered by O1 only: 0.2. N2 is covered by O1 and O2 equally: (0.2 + 0.5) / 2 = 0.35.
    assert!((num(&rows[0], "rate") - 0.2).abs() < 1e-3, "{rows:?}");
    assert!((num(&rows[1], "rate") - 0.35).abs() < 1e-3, "{rows:?}");
    env.db.drop_db().await;
}

#[tokio::test]
async fn a_gap_is_reported_as_uncovered_and_mean_uses_covered_sources_only() {
    let env = Env::new().await;
    let from = env
        .boundary("gapold", &[("O1", 0.0, 3.0), ("O2", 3.0, 4.0)])
        .await;
    let to = env.boundary("gapnew", &[("N1", 0.0, 2.0)]).await;
    let ds = env.file_dataset(&from).await;
    let (status, body) = env
        .reaggregate(
            json!({"dataset": ds, "from": from, "to": to, "method": "sum", "columns": ["people"]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // O1 keeps 2/3 of 30 = 20; O2 (10) and the other third of O1 (10) land nowhere.
    // Area weights come from tiles, so this is close to 20 rather than exact.
    assert!(
        (body["uncovered"]["people"].as_f64().unwrap() - 20.0).abs() < 0.01,
        "{body}"
    );
    let (status, body) = env
        .reaggregate(
            json!({"dataset": ds, "from": from, "to": to, "method": "mean", "columns": ["rate"]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let rows = env
        .rows(body["dataset_id"].as_str().unwrap(), "pcode, rate")
        .await;
    assert!((num(&rows[0], "rate") - 0.2).abs() < 1e-3, "{rows:?}");
    env.db.drop_db().await;
}

#[tokio::test]
async fn units_without_a_crosswalk_row_are_counted_as_unmatched() {
    let env = Env::new().await;
    let (from, to) = env.pair_a().await;
    let ds = env.file_dataset(&from).await;
    // O2 has no row: it is unmatched, so N2 holds only O1's share.
    let cw = env
        .crosswalk_file(
            &from,
            &to,
            "from_code,to_code,weight\nO1,N1,0.666666666666667\nO1,N2,0.333333333333333\n",
        )
        .await;
    let (status, body) = env.reaggregate(json!({"dataset": ds, "from": from, "to": to, "crosswalk": cw, "method": "sum", "columns": ["people"]})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["unmatched"], 1);
    env.db.drop_db().await;
}

#[tokio::test]
async fn refusals_say_what_to_change() {
    let env = Env::new().await;
    let (from, to) = env.pair_a().await;
    let ds = env.file_dataset(&from).await;
    // Non-numeric column.
    let (s, b) = env
        .reaggregate(
            json!({"dataset": ds, "from": from, "to": to, "method": "sum", "columns": ["label"]}),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    // A column named twice.
    let (s, b) = env.reaggregate(json!({"dataset": ds, "from": from, "to": to, "method": "sum", "columns": ["people", "people"]})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    // A hostile column name is not in the schema, so it never reaches SQL.
    let (s, b) = env.reaggregate(json!({"dataset": ds, "from": from, "to": to, "method": "sum", "columns": ["people\"; DROP TABLE x; --"]})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    // The dataset is keyed to `from`, so another `from` is refused.
    let (s, b) = env
        .reaggregate(json!({"dataset": ds, "from": to, "to": from, "method": "sum"}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    // A mean over a file crosswalk has no areas.
    let cw = env.crosswalk_file(&from, &to, EXACT).await;
    let (s, b) = env
        .reaggregate(
            json!({"dataset": ds, "from": from, "to": to, "crosswalk": cw, "method": "mean"}),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    // A PostGIS dataset is not a file.
    let pg = env
        .dataset(&from, Source::Postgis, "postgres://db/geo")
        .await;
    let (s, b) = env
        .reaggregate(json!({"dataset": pg, "from": from, "to": to, "method": "sum"}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    env.db.drop_db().await;
}

#[tokio::test]
async fn the_result_is_keyed_by_the_target_boundarys_code_field() {
    let env = Env::new().await;
    // The source boundary's codes are in pcode, the target's in zcta: the result must use zcta.
    let from = env
        .boundary("kold", &[("O1", 0.0, 3.0), ("O2", 3.0, 4.0)])
        .await;
    let to = env
        .boundary_with("knew", "zcta", &[("N1", 0.0, 2.0), ("N2", 2.0, 4.0)])
        .await;
    let ds = env.file_dataset(&from).await;
    let cw = env.crosswalk_file(&from, &to, EXACT).await;
    let (status, body) = env.reaggregate(json!({"dataset": ds, "from": from, "to": to, "crosswalk": cw, "method": "sum", "columns": ["people"]})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let out = body["dataset_id"].as_str().unwrap();
    let d = geo_registry::get(&env.db.pool, out).await.unwrap().unwrap();
    assert_eq!(
        d.geometry_ref,
        Some(json!({"boundary": to, "join_key": "zcta"}))
    );
    let names: Vec<&str> = d.schema["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["zcta", "people"]);
    let rows = env.rows_by(out, "zcta, people", "zcta").await;
    assert_eq!(rows[0]["zcta"], "N1", "{rows:?}");
    assert!(close(num(&rows[0], "people"), 20.0), "{rows:?}");
    assert_eq!(rows[1]["zcta"], "N2", "{rows:?}");
    env.db.drop_db().await;
}

#[tokio::test]
async fn the_reaggregate_tool_gives_the_endpoints_result() {
    let env = Env::new().await;
    let (from, to) = env.pair_a().await;
    let ds = env.file_dataset(&from).await;
    let cw = env.crosswalk_file(&from, &to, EXACT).await;
    let (status, body) = env
        .post_json(
            "/v1/llm/tools/reaggregate",
            json!({"dataset": ds, "from": from, "to": to, "crosswalk": cw, "method": "sum", "columns": ["people"]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["kind"], "reaggregated");
    assert_eq!(body["estimated"], true);
    assert_eq!(body["label"], "Estimated (custom weights)");
    assert_eq!(body["row_count"], 2);
    assert!(body.get("rows").is_none(), "no rows go to the model");
    let rows = env
        .rows(body["dataset_id"].as_str().unwrap(), "pcode, people")
        .await;
    let total: f64 = rows.iter().map(|r| num(r, "people")).sum();
    assert!(close(total, 40.0), "{total}");
    // Refusals carry the endpoint's status.
    let (status, b) = env
        .post_json(
            "/v1/llm/tools/reaggregate",
            json!({"dataset": ds, "from": to, "to": from, "method": "sum"}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    env.db.drop_db().await;
}
