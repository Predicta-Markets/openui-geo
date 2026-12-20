mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{FileStore, Kind, NewDataset, S3FileStore, S3Settings, Source};
use geo_server::app::Router;
use object_store::ObjectStore;
use object_store::path::Path as ObjectPath;
use serde_json::{Value, json};

const MIB: usize = 1024 * 1024;
const BUCKET: &str = "openui-geo";

/// A short unique suffix, so parallel tests never share an ID or an S3 key.
fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// A file under the repository's testdata directory.
fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name)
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

/// A router with managed storage on RustFS, a 4 MiB boundary limit and the fixture sources allowed.
struct Env {
    app: Router,
    db: TestDb,
    store: Arc<S3FileStore>,
    /// Keeps the scratch folder alive for the test.
    _scratch: tempfile::TempDir,
    /// `s3://` prefix under which this test's fixtures are uploaded.
    fixtures: String,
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
            (
                "GEO_ALLOWED_SOURCE_PREFIXES",
                "s3://openui-geo/,http://rustfs:9000/,https://10.0.0.1/,https://169.254.169.254/",
            ),
            // rustfs resolves to a private address in compose; this opt-in is why local sources work.
            ("GEO_ALLOW_PRIVATE_SOURCES", "rustfs:9000"),
            ("GEO_SCRATCH_DIR", scratch.path().to_str().unwrap()),
            ("GEO_BOUNDARY_MAX_BYTES", "4194304"),
        ]);
        let store = Arc::new(S3FileStore::new(settings).unwrap());
        let app = router_with_pool(config, db.pool.clone(), store.clone());
        let fixtures = format!("test-fixtures/{}", unique());
        Self {
            app,
            db,
            store,
            _scratch: scratch,
            fixtures,
        }
    }

    /// Uploads a testdata file for this test and returns its `s3://` URL.
    async fn fixture(&self, name: &str) -> String {
        let key = format!("{}/{name}", self.fixtures);
        self.store.put(&key, &testdata(name)).await.unwrap();
        format!("s3://{BUCKET}/{key}")
    }

    /// Uploads bytes for this test and returns its `s3://` URL.
    async fn post_json(&self, token: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/boundaries")
            .header("authorization", format!("Bearer {token}"))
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

    /// A multipart upload with the given metadata and file, as the tests send it.
    async fn upload(&self, fields: &[(&str, &str)], file: &[u8]) -> (StatusCode, Vec<u8>) {
        let (content_type, body) = multipart(fields, Some(("wards.geojson", file)));
        let req = Request::builder()
            .method("POST")
            .uri("/v1/boundaries")
            .header("authorization", "Bearer tok-levdex")
            .header("content-type", content_type)
            .body(Body::from(body))
            .unwrap();
        let (res, bytes) = send(&self.app, req).await;
        (res.status(), bytes)
    }

    async fn delete(&self, token: &str, id: &str) -> (StatusCode, Value) {
        let (res, bytes) = send(
            &self.app,
            request("DELETE", &format!("/v1/datasets/{id}"), token),
        )
        .await;
        (
            res.status(),
            if bytes.is_empty() {
                Value::Null
            } else {
                json(&bytes)
            },
        )
    }

    async fn list(&self, token: &str) -> Vec<String> {
        let (res, bytes) = send(&self.app, get_with_token("/v1/boundaries", token)).await;
        assert_eq!(res.status(), StatusCode::OK);
        json(&bytes)["boundaries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["brief"].as_str().unwrap().to_string())
            .collect()
    }

    /// The keys of this boundary's objects in the bucket. Each registration attempt writes
    /// `boundaries/<id>-<hex>.pmtiles` and `boundaries/<id>-<hex>.zones.parquet`, and an ID has no `-`.
    async fn objects_for(&self, id: &str) -> Vec<String> {
        let client = geo_registry::s3::client(&s3(), BUCKET).unwrap();
        let prefix = format!("boundaries/{id}-");
        client
            .list_with_delimiter(Some(&ObjectPath::from("boundaries")))
            .await
            .unwrap()
            .objects
            .iter()
            .map(|o| o.location.as_ref().to_string())
            .filter(|k| k.starts_with(&prefix))
            .collect()
    }

    /// True when a tiles object of this boundary is in the bucket.
    async fn object_exists(&self, id: &str) -> bool {
        self.objects_for(id)
            .await
            .iter()
            .any(|k| k.ends_with(".pmtiles"))
    }

    async fn finish(self) {
        self.db.drop_db().await;
    }
}

fn county_json(id: &str, url: &str) -> Value {
    json!({
        "id": id, "level": "adm2", "vintage": "2022", "code_field": "pcode",
        "code_system": "pcode", "name_field": "county_name", "source": "Test survey",
        "licence": "CC-BY-4.0", "url": url,
    })
}

fn ward_json(id: &str, parent: &str, url: &str) -> Value {
    json!({
        "id": id, "level": "adm3", "vintage": "2022", "code_field": "pcode",
        "code_system": "pcode", "name_field": "ward_name", "unit_label": "ward",
        "parent": parent, "parent_code_field": "parent_pcode", "source": "Test survey",
        "licence": "CC-BY-4.0", "url": url,
    })
}

/// The text parts of a ward upload, with the parent and ID chosen by the test.
fn ward_fields<'a>(id: &'a str, parent: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("id", id),
        ("level", "adm3"),
        ("vintage", "2022"),
        ("code_field", "pcode"),
        ("code_system", "pcode"),
        ("parent", parent),
        ("parent_code_field", "parent_pcode"),
        ("source", "Test survey"),
        ("licence", "CC-BY-4.0"),
    ]
}

/// A multipart body with text parts and an optional `file` part.
fn multipart(fields: &[(&str, &str)], file: Option<(&str, &[u8])>) -> (String, Vec<u8>) {
    let b = "oug17-boundary-boundary";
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

/// A GeoJSON file of square wards. `pad` adds a property of that many bytes to the first feature.
fn wards_geojson(features: &[(&str, &str, &str)], pad: usize) -> Vec<u8> {
    let mut feats = Vec::new();
    for (i, (code, name, parent)) in features.iter().enumerate() {
        let x = 36.7 + (i as f64) * 0.01;
        let mut props = json!({"pcode": code, "ward_name": name, "parent_pcode": parent});
        if i == 0 && pad > 0 {
            props["note"] = json!("x".repeat(pad));
        }
        feats.push(json!({
            "type": "Feature",
            "properties": props,
            "geometry": {"type": "Polygon", "coordinates": [[[x, -1.3], [x + 0.005, -1.3], [x + 0.005, -1.295], [x, -1.3]]]},
        }));
    }
    json!({"type": "FeatureCollection", "features": feats})
        .to_string()
        .into_bytes()
}

#[tokio::test]
async fn two_level_hierarchy_registers_from_urls_and_lists_briefs() {
    let env = Env::new().await;
    let u = unique();
    let county = format!("bnd_ke_{u}_adm2_2022");
    let ward = format!("bnd_ke_{u}_adm3_2022");
    let county_url = env.fixture("nairobi_counties_sample.geoparquet").await;
    let ward_url = env.fixture("nairobi_wards_sample.geoparquet").await;

    let (status, body) = env
        .post_json("tok-levdex", county_json(&county, &county_url))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["dataset"]["row_count"], 2);
    assert_eq!(body["dataset"]["owner_host"], "levdex");

    let (status, body) = env
        .post_json("tok-levdex", ward_json(&ward, &county, &ward_url))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["spec"]["parent"], county.as_str());
    assert_eq!(body["dataset"]["row_count"], 12);

    let lines = env.list("tok-levdex").await;
    assert!(
        lines.contains(&format!("{ward}: 12 wards, code=pcode, parent={county}")),
        "{lines:?}"
    );
    assert!(
        lines.contains(&format!("{county}: 2 units, code=pcode, parent=none")),
        "{lines:?}"
    );
    // The other host sees neither.
    assert!(env.list("tok-other").await.is_empty());

    for id in [&ward, &county] {
        env.delete("tok-levdex", id).await;
    }
    env.finish().await;
}

#[tokio::test]
async fn refusals_carry_specific_messages() {
    let env = Env::new().await;
    let u = unique();
    let county = format!("bnd_ke_{u}_adm2_2022");
    let county_url = env.fixture("nairobi_counties_sample.geoparquet").await;

    let mut gadm = county_json(&format!("bnd_ke_{u}_gadm_2022"), &county_url);
    gadm["source"] = json!("GADM 4.1");
    let (status, body) = env.post_json("tok-levdex", gadm).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("non-commercial"),
        "{body}"
    );

    let mut unlicensed = county_json(&county, &county_url);
    unlicensed["licence"] = json!("");
    let (status, body) = env.post_json("tok-levdex", unlicensed).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("licence is required"),
        "{body}"
    );

    let mut bad_id = county_json("bnd_Ke_2022", &county_url);
    bad_id["vintage"] = json!("2022");
    let (status, body) = env.post_json("tok-levdex", bad_id).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("lowercase"),
        "{body}"
    );

    let mut extra = county_json(&county, &county_url);
    extra["colour"] = json!("red");
    let (status, body) = env.post_json("tok-levdex", extra).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unknown field"),
        "{body}"
    );

    let (status, _) = env
        .post_json("tok-levdex", county_json(&county, &county_url))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = env
        .post_json("tok-levdex", county_json(&county, &county_url))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("already registered")
    );

    // Duplicate codes in an upload are named.
    let ward_id = format!("bnd_ke_{u}_adm3_2022");
    let dup = wards_geojson(
        &[("KE047001", "A", "KE047A"), ("KE047001", "B", "KE047A")],
        0,
    );
    let (status, bytes) = env.upload(&ward_fields(&ward_id, &county), &dup).await;
    let body = json(&bytes);
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("repeats"),
        "{body}"
    );

    // A parent code that is not a code of the parent.
    let unresolved = wards_geojson(&[("KE047001", "A", "KE047Z")], 0);
    let (status, bytes) = env
        .upload(&ward_fields(&ward_id, &county), &unresolved)
        .await;
    let body = json(&bytes);
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("KE047Z"),
        "{body}"
    );

    // A body that is neither JSON nor a form is refused.
    let req = Request::builder()
        .method("POST")
        .uri("/v1/boundaries")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "text/plain")
        .body(Body::from("hello"))
        .unwrap();
    let (res, _) = send(&env.app, req).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    env.delete("tok-levdex", &county).await;
    env.finish().await;
}

/// A boundary whose URL is on the prefix list but resolves to a private or metadata address is
/// refused before any byte is read. The prefix list grants no exemption.
#[tokio::test]
async fn private_and_metadata_urls_are_refused_for_boundary_registration() {
    let env = Env::new().await;
    for url in [
        "https://10.0.0.1/nairobi_counties.geoparquet",
        "https://169.254.169.254/latest/meta-data/counties.geoparquet",
    ] {
        let u = unique();
        let county = county_json(&format!("bnd_ke_{u}_adm2_2022"), url);
        let (status, body) = env.post_json("tok-levdex", county).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{url}: {body}");
        let msg = body["error"]["message"].as_str().unwrap_or_default();
        assert!(msg.contains("private"), "{msg}");
    }
}

#[tokio::test]
async fn a_parent_the_host_cannot_see_is_not_found_and_the_child_is_not_registered() {
    let env = Env::new().await;
    let u = unique();
    let county = format!("bnd_ke_{u}_adm2_2022");
    let ward = format!("bnd_ke_{u}_adm3_2022");
    let county_url = env.fixture("nairobi_counties_sample.geoparquet").await;
    let ward_url = env.fixture("nairobi_wards_sample.geoparquet").await;

    let (status, _) = env
        .post_json("tok-other", county_json(&county, &county_url))
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, body) = env
        .post_json("tok-levdex", ward_json(&ward, &county, &ward_url))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["message"], "no such boundary");
    assert!(
        env.list("tok-levdex").await.is_empty(),
        "the child must not be registered"
    );
    assert_eq!(env.list("tok-other").await.len(), 1);
    assert!(
        !env.object_exists(&ward).await,
        "nothing was uploaded for the refused child"
    );

    env.delete("tok-other", &county).await;
    env.finish().await;
}

#[tokio::test]
async fn the_zones_file_is_written_with_the_tiles_and_removed_with_them() {
    let env = Env::new().await;
    let u = unique();
    let county = format!("bnd_ke_{u}_adm2_2022");
    let url = env.fixture("nairobi_counties_sample.geoparquet").await;

    let (status, body) = env
        .post_json("tok-levdex", county_json(&county, &url))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let record = geo_registry::get(&env.db.pool, &county)
        .await
        .unwrap()
        .expect("registered");
    let zones = geo_registry::boundary_register::zones_location(&record.location)
        .expect("tiles location ends in .pmtiles");
    let keys = env.objects_for(&county).await;
    assert_eq!(keys.len(), 2, "{keys:?}");
    assert!(
        keys.iter().any(|k| k.ends_with(".zones.parquet")),
        "{keys:?}"
    );
    // A GeoParquet file starts and ends with the Parquet magic bytes.
    let (bucket, key) = geo_registry::s3::split_s3_url(&zones).unwrap();
    assert_eq!(bucket, BUCKET);
    let client = geo_registry::s3::client(&s3(), BUCKET).unwrap();
    let bytes = client
        .get(&ObjectPath::from(key))
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"PAR1") && bytes.ends_with(b"PAR1"));

    assert_eq!(
        env.delete("tok-levdex", &county).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(
        env.objects_for(&county).await.is_empty(),
        "tiles and zones go with the record"
    );
    env.finish().await;
}

#[tokio::test]
async fn a_failed_commit_removes_both_the_tiles_and_the_zones_file() {
    let env = Env::new().await;
    let u = unique();
    let county = format!("bnd_ke_{u}_adm2_2022_refuse");
    let url = env.fixture("nairobi_counties_sample.geoparquet").await;
    // Forces the commit to fail for this ID only: the test database is its own.
    sqlx::query(
        "CREATE FUNCTION refuse_test_insert() RETURNS trigger AS $$ BEGIN \
         IF NEW.id LIKE '%_refuse' THEN RAISE EXCEPTION 'refused by test'; END IF; \
         RETURN NEW; END $$ LANGUAGE plpgsql",
    )
    .execute(&env.db.pool)
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER refuse_test_insert BEFORE INSERT ON datasets \
         FOR EACH ROW EXECUTE FUNCTION refuse_test_insert()",
    )
    .execute(&env.db.pool)
    .await
    .unwrap();

    let (status, body) = env
        .post_json("tok-levdex", county_json(&county, &url))
        .await;
    assert_ne!(status, StatusCode::CREATED, "{body}");
    assert!(
        env.objects_for(&county).await.is_empty(),
        "no object may be left behind"
    );
    env.finish().await;
}

#[tokio::test]
async fn deleting_a_parent_with_children_is_refused_and_keeps_its_file() {
    let env = Env::new().await;
    let u = unique();
    let county = format!("bnd_ke_{u}_adm2_2022");
    let ward = format!("bnd_ke_{u}_adm3_2022");
    let county_url = env.fixture("nairobi_counties_sample.geoparquet").await;
    let ward_url = env.fixture("nairobi_wards_sample.geoparquet").await;
    env.post_json("tok-levdex", county_json(&county, &county_url))
        .await;
    env.post_json("tok-levdex", ward_json(&ward, &county, &ward_url))
        .await;

    let (status, body) = env.delete("tok-levdex", &county).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("child boundaries"),
        "{body}"
    );
    assert!(env.object_exists(&county).await, "the file must stay");

    assert_eq!(
        env.delete("tok-levdex", &ward).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        env.delete("tok-levdex", &county).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(
        env.objects_for(&county).await.is_empty(),
        "the files go with the record"
    );
    env.finish().await;
}

#[tokio::test]
async fn deleting_a_referenced_boundary_is_refused_until_the_reference_is_gone() {
    let env = Env::new().await;
    let u = unique();
    let ward = format!("bnd_ke_{u}_adm3_2022");
    let ward_url = env.fixture("nairobi_wards_sample.geoparquet").await;
    let mut flat = ward_json(&ward, "", &ward_url);
    flat.as_object_mut().unwrap().remove("parent");
    flat.as_object_mut().unwrap().remove("parent_code_field");
    let (status, body) = env.post_json("tok-levdex", flat).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    // A table that names the boundary (the reference is recorded; the join is checked in Phase 4).
    let table_id = format!("ds_{u}_table");
    let table = NewDataset {
        id: table_id.clone(),
        kind: Kind::Table,
        source: Source::Duckdb,
        name: "Wards by code".into(),
        location: "s3://openui-geo/test.geoparquet".into(),
        tiles_path: None,
        geometry_ref: Some(json!({"boundary": ward, "join_key": "pcode"})),
        crs_source: None,
        schema: json!({"columns": [{"name": "pcode", "type": "string"}]}),
        provenance: json!({}),
        owner_host: "levdex".into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: None,
        extent: None,
        stats: None,
    };
    geo_registry::insert(&env.db.pool, &table).await.unwrap();

    let (status, body) = env.delete("tok-levdex", &ward).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("referenced by a dataset"),
        "{body}"
    );
    assert!(env.object_exists(&ward).await, "the file must stay");

    assert_eq!(
        env.delete("tok-levdex", &table_id).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        env.delete("tok-levdex", &ward).await.0,
        StatusCode::NO_CONTENT
    );
    env.finish().await;
}

#[tokio::test]
async fn uploads_above_the_default_body_limit_are_accepted_and_the_limit_is_enforced() {
    let env = Env::new().await;
    let u = unique();
    // About 3 MiB: above axum's 2 MB default, under the 4 MiB limit of this test.
    let big = wards_geojson(&[("KE047001", "Ward one", "KE047A")], 3 * MIB);
    assert!(big.len() > 2 * MIB && big.len() < 4 * MIB, "{}", big.len());
    let id = format!("bnd_ke_{u}_big_2022");
    let fields = [
        ("id", id.as_str()),
        ("level", "adm3"),
        ("vintage", "2022"),
        ("code_field", "pcode"),
        ("code_system", "pcode"),
        ("name_field", "ward_name"),
        ("source", "Test survey"),
        ("licence", "CC-BY-4.0"),
    ];
    let (status, bytes) = env.upload(&fields, &big).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    env.delete("tok-levdex", &id).await;

    // 5 MiB: refused with the limit in the message.
    let huge_id = format!("bnd_ke_{u}_huge_2022");
    let huge_fields = [
        ("id", huge_id.as_str()),
        ("level", "adm3"),
        ("vintage", "2022"),
        ("code_field", "pcode"),
        ("code_system", "pcode"),
        ("source", "Test survey"),
        ("licence", "CC-BY-4.0"),
    ];
    let huge = wards_geojson(&[("KE047001", "Ward one", "KE047A")], 5 * MIB);
    let (status, bytes) = env.upload(&huge_fields, &huge).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let v = json(&bytes);
    assert_eq!(
        v["error"]["message"], "boundary file is larger than 4 MiB",
        "{v}"
    );
    env.finish().await;
}

#[tokio::test]
async fn auth_is_required_on_both_routes() {
    let env = Env::new().await;
    let (res, _) = send(&env.app, get("/v1/boundaries")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let req = Request::builder()
        .method("POST")
        .uri("/v1/boundaries")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let (res, _) = send(&env.app, req).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    env.finish().await;
}
