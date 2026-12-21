mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{S3FileStore, S3Settings};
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

struct Env {
    app: Router,
    db: TestDb,
    _scratch: tempfile::TempDir,
    /// The scratch folder the server works in: it must be empty after each request.
    scratch_path: std::path::PathBuf,
    /// Boundary IDs are unique per test so parallel tests never clash.
    tag: String,
    store: Arc<S3FileStore>,
}

fn base_config(
    db_url: &str,
    scratch: &str,
    extra: &[(String, String)],
) -> geo_server::config::Config {
    let settings = s3();
    let mut pairs: Vec<(String, String)> = vec![
        ("GEO_DATABASE_URL".into(), db_url.into()),
        (
            "GEO_S3_ENDPOINT_URL".into(),
            settings.endpoint_url.clone().unwrap(),
        ),
        ("GEO_S3_BUCKET".into(), settings.bucket.clone()),
        ("GEO_S3_REGION".into(), settings.region.clone()),
        ("AWS_ACCESS_KEY_ID".into(), settings.access_key_id.clone()),
        (
            "AWS_SECRET_ACCESS_KEY".into(),
            settings.secret_access_key.clone(),
        ),
        ("GEO_SCRATCH_DIR".into(), scratch.into()),
        ("GEO_BOUNDARY_MAX_BYTES".into(), "4194304".into()),
    ];
    for (k, v) in extra {
        pairs.push((k.clone(), v.clone()));
    }
    let refs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    config_with(&refs)
}

impl Env {
    async fn new() -> Self {
        let db = TestDb::new().await;
        let scratch = tempfile::tempdir().unwrap();
        let scratch_path = scratch.path().to_path_buf();
        let config = base_config(&db.url, scratch_path.to_str().unwrap(), &[]);
        let store = Arc::new(S3FileStore::new(s3()).unwrap());
        let app = router_with_pool(config, db.pool.clone(), store.clone());
        Self {
            app,
            db,
            _scratch: scratch,
            scratch_path,
            tag: unique(),
            store,
        }
    }

    /// A second app over the same database and store, with extra settings (for example a missing GDAL).
    fn app_with(&self, extra: &[(String, String)]) -> Router {
        let config = base_config(&self.db.url, self.scratch_path.to_str().unwrap(), extra);
        router_with_pool(config, self.db.pool.clone(), self.store.clone())
    }

    /// Posts an area crosswalk request as `token`.
    async fn area(&self, token: &str, from: &str, to: &str) -> (StatusCode, Value) {
        self.area_via(&self.app, token, from, to).await
    }

    async fn area_via(
        &self,
        app: &Router,
        token: &str,
        from: &str,
        to: &str,
    ) -> (StatusCode, Value) {
        let body = json!({"from": from, "to": to, "weights": "area"}).to_string();
        let req = Request::builder()
            .method("POST")
            .uri("/v1/crosswalks")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let (res, bytes) = send(app, req).await;
        (
            res.status(),
            if bytes.is_empty() {
                Value::Null
            } else {
                json(&bytes)
            },
        )
    }

    /// The stored weight rows of a crosswalk: (from, to, weight, overlap).
    async fn weights(&self, id: &str) -> Vec<(String, String, f64, Option<f64>)> {
        use sqlx::Row;
        sqlx::query("SELECT from_code, to_code, weight, overlap FROM crosswalk_weights WHERE crosswalk_id = $1 ORDER BY from_code, to_code")
            .bind(id)
            .fetch_all(&self.db.pool)
            .await
            .unwrap()
            .iter()
            .map(|r| (r.get("from_code"), r.get("to_code"), r.get("weight"), r.get("overlap")))
            .collect()
    }

    fn scratch_is_empty(&self) -> bool {
        std::fs::read_dir(&self.scratch_path)
            .unwrap()
            .next()
            .is_none()
    }

    /// Registers a boundary of square units from an upload, as host `levdex`.
    async fn boundary(&self, name: &str, squares: &[(&str, f64, f64)]) -> String {
        let id = format!("bnd_{name}_{}_2020", self.tag);
        let feats: Vec<Value> = squares
            .iter()
            .map(|(code, x0, x1)| {
                json!({
                    "type": "Feature",
                    "properties": {"pcode": code},
                    "geometry": {"type": "Polygon", "coordinates": [[
                        [x0, 0.0], [x1, 0.0], [x1, 1.0], [x0, 1.0], [x0, 0.0]
                    ]]}
                })
            })
            .collect();
        let file = json!({"type": "FeatureCollection", "features": feats}).to_string();
        let fields = [
            ("id", id.as_str()),
            ("level", "adm3"),
            ("vintage", "2020"),
            ("code_field", "pcode"),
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

    /// Posts a crosswalk file as `token`, with `from` and `to` boundary IDs.
    async fn crosswalk(
        &self,
        token: &str,
        from: &str,
        to: &str,
        weights: &str,
        csv: &str,
    ) -> (StatusCode, Value) {
        let fields = [("from", from), ("to", to), ("weights", weights)];
        let (ct, body) = multipart(&fields, Some(("weights.csv", csv.as_bytes())));
        let (res, bytes) = send(&self.app, post("/v1/crosswalks", token, ct, body)).await;
        (
            res.status(),
            if bytes.is_empty() {
                Value::Null
            } else {
                json(&bytes)
            },
        )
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

/// The multipart body builder, as the boundary tests use it.
fn multipart(fields: &[(&str, &str)], file: Option<(&str, &[u8])>) -> (String, Vec<u8>) {
    let b = "oug31-crosswalk-boundary";
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend(
            format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    if let Some((name, bytes)) = file {
        body.extend(
            format!(
                "--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend(format!("--{b}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={b}"), body)
}

/// Pair A units: old1 = [0,3], old2 = [3,4]; new1 = [0,2], new2 = [2,4] (each x 0..1).
fn old_units() -> Vec<(&'static str, f64, f64)> {
    vec![("O1", 0.0, 3.0), ("O2", 3.0, 4.0)]
}

fn new_units() -> Vec<(&'static str, f64, f64)> {
    vec![("N1", 0.0, 2.0), ("N2", 2.0, 4.0)]
}

async fn pair_a(env: &Env) -> (String, String) {
    let from = env.boundary("old", &old_units()).await;
    let to = env.boundary("new", &new_units()).await;
    (from, to)
}

#[tokio::test]
async fn a_host_weights_file_registers_with_its_rows() {
    let env = Env::new().await;
    let (from, to) = pair_a(&env).await;
    let csv = "from_code,to_code,weight\nO1,N1,0.6666666667\nO1,N2,0.3333333333\nO2,N2,1\n";
    let (status, body) = env.crosswalk("tok-levdex", &from, &to, "custom", csv).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["rows"], 3);
    assert_eq!(body["weights"], "custom");
    assert_eq!(body["approximate"], false);
    assert!(body["id"].as_str().unwrap().starts_with("cw_"));
    env.db.drop_db().await;
}

#[tokio::test]
async fn unknown_codes_and_bad_weights_are_refused() {
    let env = Env::new().await;
    let (from, to) = pair_a(&env).await;
    let (status, body) = env
        .crosswalk(
            "tok-levdex",
            &from,
            &to,
            "custom",
            "from_code,to_code,weight\nO9,N1,1\n",
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["error"]["message"].as_str().unwrap().contains("O9"));

    let (status, _) = env
        .crosswalk(
            "tok-levdex",
            &from,
            &to,
            "custom",
            "from_code,to_code,weight\nO1,N1,-0.5\n",
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, body) = env
        .crosswalk(
            "tok-levdex",
            &from,
            &to,
            "custom",
            "from_code,to_code,weight\nO1,N1,0.7\nO1,N2,0.6\n",
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["error"]["message"].as_str().unwrap().contains("O1"));
    env.db.drop_db().await;
}

#[tokio::test]
async fn another_hosts_boundary_is_hidden() {
    let env = Env::new().await;
    let (from, to) = pair_a(&env).await;
    let (status, body) = env
        .crosswalk(
            "tok-other",
            &from,
            &to,
            "custom",
            "from_code,to_code,weight\nO1,N1,1\n",
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    env.db.drop_db().await;
}

#[tokio::test]
async fn the_route_is_in_the_openapi_document() {
    let (res, body) = send(&router(), get("/openapi.json")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(json(&body)["paths"]["/v1/crosswalks"].is_object());
}

/// Relative closeness, the tolerance the area tests use (tile quantisation).
fn close(got: f64, want: f64) -> bool {
    (got - want).abs() <= 1e-3 * want.abs().max(1e-12)
}

fn weight_of(rows: &[(String, String, f64, Option<f64>)], from: &str, to: &str) -> Option<f64> {
    rows.iter().find(|r| r.0 == from && r.1 == to).map(|r| r.2)
}

fn gdal_missing() -> Vec<(String, String)> {
    vec![("GEO_OGR2OGR".into(), "/nonexistent/ogr2ogr".into())]
}

#[tokio::test]
async fn an_area_crosswalk_of_a_full_cover_has_the_hand_computed_weights() {
    let env = Env::new().await;
    let (from, to) = pair_a(&env).await;
    let (status, body) = env.area("tok-levdex", &from, &to).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["weights"], "area");
    assert_eq!(body["approximate"], true);
    assert_eq!(body["zoom"], 12);
    assert_eq!(body["rows"], 3);
    let rows = env.weights(body["id"].as_str().unwrap()).await;
    // old1 = [0,3] splits 2/3 and 1/3; old2 = [3,4] lies wholly in new2.
    assert!(close(weight_of(&rows, "O1", "N1").unwrap(), 2.0 / 3.0));
    assert!(close(weight_of(&rows, "O1", "N2").unwrap(), 1.0 / 3.0));
    assert!(close(weight_of(&rows, "O2", "N2").unwrap(), 1.0));
    // Full cover: every source's weights sum to 1.
    assert!(close(
        weight_of(&rows, "O1", "N1").unwrap() + weight_of(&rows, "O1", "N2").unwrap(),
        1.0
    ));
    // Overlap is stored, in square metres, and is positive.
    assert!(rows.iter().all(|r| r.3.unwrap_or(0.0) > 0.0));
    assert!(
        env.scratch_is_empty(),
        "the work directory is removed after the request"
    );
    env.db.drop_db().await;
}

#[tokio::test]
async fn an_area_crosswalk_with_a_gap_leaves_the_uncovered_share_out() {
    let env = Env::new().await;
    let from = env.boundary("gapold", &old_units()).await;
    // Only new1 = [0,2] exists: old1 keeps 2/3 of itself, old2 lands nowhere.
    let to = env.boundary("gapnew", &[("N1", 0.0, 2.0)]).await;
    let (status, body) = env.area("tok-levdex", &from, &to).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let rows = env.weights(body["id"].as_str().unwrap()).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(close(weight_of(&rows, "O1", "N1").unwrap(), 2.0 / 3.0));
    assert!(weight_of(&rows, "O2", "N1").is_none());
    env.db.drop_db().await;
}

#[tokio::test]
async fn a_missing_gdal_answers_503_and_leaves_nothing_behind() {
    let env = Env::new().await;
    let (from, to) = pair_a(&env).await;
    let broken = env.app_with(&gdal_missing());
    let (status, body) = env.area_via(&broken, "tok-levdex", &from, &to).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(env.scratch_is_empty());
    env.db.drop_db().await;
}

#[tokio::test]
async fn an_area_crosswalk_is_refused_for_a_boundary_another_host_owns() {
    let env = Env::new().await;
    let (from, to) = pair_a(&env).await;
    let (status, body) = env.area("tok-other", &from, &to).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    env.db.drop_db().await;
}
