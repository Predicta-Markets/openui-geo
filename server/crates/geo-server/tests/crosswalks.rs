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
    /// Unique suffix so parallel tests never share a boundary ID.
    tag: String,
}

impl Env {
    async fn new() -> Self {
        let db = TestDb::new().await;
        let scratch = tempfile::tempdir().unwrap();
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
            ("GEO_BOUNDARY_MAX_BYTES", "4194304"),
        ]);
        let store = Arc::new(S3FileStore::new(settings).unwrap());
        let app = router_with_pool(config, db.pool.clone(), store);
        Self {
            app,
            db,
            _scratch: scratch,
            tag: unique(),
        }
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
        assert_eq!(res.status(), StatusCode::CREATED, "{}", String::from_utf8_lossy(&bytes));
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
        (res.status(), if bytes.is_empty() { Value::Null } else { json(&bytes) })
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
            format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes(),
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
        .crosswalk("tok-levdex", &from, &to, "custom", "from_code,to_code,weight\nO9,N1,1\n")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["error"]["message"].as_str().unwrap().contains("O9"));

    let (status, _) = env
        .crosswalk("tok-levdex", &from, &to, "custom", "from_code,to_code,weight\nO1,N1,-0.5\n")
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
        .crosswalk("tok-other", &from, &to, "custom", "from_code,to_code,weight\nO1,N1,1\n")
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
