//! Registration by upload and by URL, against the run's PostGIS and rustfs. No internet.
mod common;
use std::path::PathBuf;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_server::error::ApiError;
use geo_server::ingest::fetch;
use serde_json::{Value, json};

const TOKEN: &str = "tok-levdex";
const PREFIX: &str = "s3://openui-geo/tests/";
/// A host-owned bucket, separate from the managed one, as a host like Levdex would use.
const HOST_BUCKET: &str = "openui-geo-host-outputs";

fn testdata(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

struct Part {
    name: &'static str,
    filename: Option<&'static str>,
    data: Vec<u8>,
}

fn part(name: &'static str, data: impl Into<Vec<u8>>) -> Part {
    Part {
        name,
        filename: None,
        data: data.into(),
    }
}

fn file(filename: &'static str, data: Vec<u8>) -> Part {
    Part {
        name: "file",
        filename: Some(filename),
        data,
    }
}

fn upload(parts: Vec<Part>) -> Request<Body> {
    let boundary = "geotestboundary";
    let mut body = Vec::new();
    for p in parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match p.filename {
            Some(f) => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{}\"; filename=\"{f}\"\r\nContent-Type: application/octet-stream\r\n\r\n", p.name).as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{}\"\r\n\r\n", p.name).as_bytes(),
            ),
        }
        body.extend_from_slice(&p.data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Request::builder()
        .method("POST")
        .uri("/v1/datasets")
        .header("authorization", format!("Bearer {TOKEN}"))
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap()
}

fn post_url(url: &str, kind: &str, extra: Value) -> Request<Body> {
    let mut body = json!({ "url": url, "kind": kind });
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    Request::builder()
        .method("POST")
        .uri("/v1/datasets")
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn error_code(body: &[u8]) -> String {
    json(body)["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// A fresh database, the app, and the S3 store the app writes to.
async fn app(
    extra: &[(&str, &str)],
) -> (TestDb, geo_server::app::Router, geo_server::config::Config) {
    let db = TestDb::new().await;
    let mut pairs = vec![("GEO_ALLOWED_SOURCE_PREFIXES", PREFIX)];
    pairs.extend_from_slice(extra);
    let config = config_with(&pairs);
    let store = Arc::new(s3_store(&config));
    let router = router_with_pool(config.clone(), db.pool.clone(), store);
    (db, router, config)
}

/// Keys written under a prefix, through the same S3 settings the app uses.
async fn keys(config: &geo_server::config::Config, prefix: &str) -> Vec<String> {
    s3_store(config)
        .list_keys(prefix)
        .await
        .unwrap_or_else(|e| panic!("list {prefix}: {e}"))
}

async fn put_test_object(config: &geo_server::config::Config, key: &str, bytes: &[u8]) {
    let path = std::env::temp_dir().join(format!("geo-put-{}", uuid::Uuid::new_v4().simple()));
    std::fs::write(&path, bytes).unwrap();
    // Test objects go under tests/, which the store does not write to; use the client directly.
    s3_store(config).put_test_object(key, &path).await.unwrap();
    std::fs::remove_file(path).ok();
}

#[tokio::test]
async fn every_fixture_registers_with_an_id_and_a_brief() {
    let (db, app, _) = app(&[]).await;
    let cases: &[(&str, &str)] = &[
        ("parcels_utm37s.zip", "vector"),
        ("parcels_sample.geojson", "vector"),
        ("parcels_sample.gpkg", "vector"),
        ("clinics_latlon.csv", "points"),
        ("parcels_wkt.csv", "vector"),
        ("rainfall_plain.tif", "raster"),
        ("nairobi_wards_sample.geoparquet", "vector"),
        ("stages_sample.geoparquet", "points"),
        ("wards_sample.pmtiles", "vector"),
        ("rainfall_sample.tif", "raster"),
        ("projection_sample.parquet", "table"),
    ];
    for (name, kind) in cases {
        let (res, body) = send(&app, upload(vec![file(name, testdata(name))])).await;
        assert_eq!(
            res.status(),
            StatusCode::CREATED,
            "{name}: {}",
            String::from_utf8_lossy(&body)
        );
        let v = json(&body);
        assert!(v["id"].as_str().unwrap().starts_with("ds_"), "{name}");
        assert_eq!(v["kind"], *kind, "{name}");
        assert!(!v["brief"].as_str().unwrap().is_empty(), "{name}");
    }
    db.drop_db().await;
}

#[tokio::test]
async fn shapefile_in_utm37s_is_reprojected_and_keeps_its_crs() {
    let (db, app, _) = app(&[]).await;
    let (res, body) = send(
        &app,
        upload(vec![file(
            "parcels_utm37s.zip",
            testdata("parcels_utm37s.zip"),
        )]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let id = json(&body)["id"].as_str().unwrap().to_string();
    let (_, body) = send(&app, get_with_token(&format!("/v1/datasets/{id}"), TOKEN)).await;
    let d = json(&body);
    assert_eq!(d["crs_source"], "EPSG:32737");
    assert_eq!(d["managed"], true);
    assert!(
        d["location"]
            .as_str()
            .unwrap()
            .starts_with("s3://openui-geo/datasets/")
    );
    assert!(d["tiles_path"].as_str().unwrap().ends_with("tiles.pmtiles"));
    let e: Vec<f64> = d["extent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert!(e[0] > 39.1 && e[2] < 39.4, "{e:?}");
    assert_eq!(d["row_count"], 3);
    db.drop_db().await;
}

#[tokio::test]
async fn declared_kind_must_match_and_projection_or_boundary_are_refused() {
    let (db, app, _) = app(&[]).await;
    let (res, body) = send(
        &app,
        upload(vec![
            part("kind", "projection"),
            file(
                "projection_sample.parquet",
                testdata("projection_sample.parquet"),
            ),
        ]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        error_code(&body),
        "unsupported_kind",
        "projection_sample.parquet sent with kind=projection"
    );

    let (res, body) = send(
        &app,
        upload(vec![
            part("kind", "boundary"),
            file("parcels_sample.geojson", testdata("parcels_sample.geojson")),
        ]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(&body), "unsupported_kind");

    let (res, body) = send(
        &app,
        upload(vec![
            part("kind", "raster"),
            file(
                "nairobi_wards_sample.geoparquet",
                testdata("nairobi_wards_sample.geoparquet"),
            ),
        ]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(&body), "kind_mismatch");
    db.drop_db().await;
}

#[tokio::test]
async fn non_geo_upload_and_corrupt_vector_return_conversion_failed_with_gdal_detail() {
    let (db, app, _) = app(&[]).await;
    let (res, body) = send(
        &app,
        upload(vec![file(
            "notes.txt",
            b"just some words, nothing geographic".to_vec(),
        )]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_error_shape(&body, "conversion_failed");

    let (res, body) = send(
        &app,
        upload(vec![file(
            "broken.geojson",
            b"{\"type\": \"FeatureCollection\", \"features\": [".to_vec(),
        )]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_error_shape(&body, "conversion_failed");
    let detail = json(&body)["error"]["detail"].as_str().unwrap().to_string();
    assert!(
        detail.contains("ERROR"),
        "GDAL message expected in detail: {detail}"
    );
    db.drop_db().await;
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in entries {
        w.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[tokio::test]
async fn zip_holding_a_vrt_is_refused_and_registers_nothing() {
    let (db, app, _) = app(&[]).await;
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata/parcels_sample.geojson")
        .canonicalize()
        .unwrap();
    // An OGR VRT that makes GDAL read a file the upload names, outside the upload.
    let vrt = format!(
        "<OGRVRTDataSource><OGRVRTLayer name=\"x\"><SrcDataSource>{}</SrcDataSource></OGRVRTLayer></OGRVRTDataSource>",
        fixture.display()
    );
    let shp = testdata("parcels_utm37s.zip");
    for (name, zip) in [
        ("only_vrt.zip", zip_of(&[("layer.vrt", vrt.as_bytes())])),
        (
            "shp_and_vrt.zip",
            zip_of(&[("layer.vrt", vrt.as_bytes()), ("parcels.shp", &shp[..64])]),
        ),
    ] {
        let (res, body) = send(&app, upload(vec![file(name, zip)])).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{name}");
        assert_error_shape(&body, "conversion_failed");
    }
    let (rows,): (i64,) = sqlx::query_as("SELECT count(*) FROM datasets")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    db.drop_db().await;
}

#[tokio::test]
async fn upload_over_two_megabytes_succeeds() {
    let (db, app, _) = app(&[]).await;
    // Just over 2 MB: a few thousand features with long descriptions, so GDAL stays quick.
    let note = "x".repeat(600);
    let mut s = String::from("{\"type\":\"FeatureCollection\",\"features\":[");
    for i in 0..4_000 {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"type\":\"Feature\",\"properties\":{{\"i\":{i},\"note\":\"{note}\"}},\"geometry\":{{\"type\":\"Point\",\"coordinates\":[{:.5},{:.5}]}}}}",
            39.0 + (i % 100) as f64 * 0.001,
            -7.0 + (i / 100) as f64 * 0.001
        ));
    }
    s.push_str("]}");
    assert!(s.len() > 2 * 1024 * 1024);
    let (res, body) = send(&app, upload(vec![file("big.geojson", s.into_bytes())])).await;
    assert_eq!(
        res.status(),
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    db.drop_db().await;
}

#[tokio::test]
async fn upload_over_the_limit_is_413() {
    let (db, app, _) = app(&[
        ("GEO_MAX_UPLOAD_BYTES", "1000000"),
        ("GEO_ASYNC_THRESHOLD_BYTES", "1000"),
    ])
    .await;
    let (res, body) = send(&app, upload(vec![file("big.bin", vec![b'x'; 1_500_000])])).await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_error_shape(&body, "payload_too_large");
    db.drop_db().await;
}

#[tokio::test]
async fn url_inside_an_allowed_prefix_is_registered_without_copying() {
    let (db, app, config) = app(&[]).await;
    let key = "tests/nairobi_wards_sample.geoparquet";
    put_test_object(&config, key, &testdata("nairobi_wards_sample.geoparquet")).await;
    let url = format!("s3://{}/{key}", config.s3.bucket.as_deref().unwrap());
    let (res, body) = send(
        &app,
        post_url(
            &url,
            "vector",
            json!({"metadata": {"name": "Wards from host"}}),
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let id = json(&body)["id"].as_str().unwrap().to_string();
    let (_, body) = send(&app, get_with_token(&format!("/v1/datasets/{id}"), TOKEN)).await;
    let d = json(&body);
    assert_eq!(d["managed"], false);
    assert_eq!(d["location"], url);
    assert_eq!(d["name"], "Wards from host");
    // Scoped to this dataset: other tests upload to the shared bucket concurrently.
    assert!(
        keys(&config, &format!("datasets/{id}/")).await.is_empty(),
        "no object may appear under the managed prefix"
    );

    // Deleting a URL registration leaves the host's object in place.
    let (res, _) = send(
        &app,
        request("DELETE", &format!("/v1/datasets/{id}"), TOKEN),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let src = s3_store(&config).list_keys("tests/").await.unwrap();
    assert!(src.iter().any(|k| k == key), "source object must remain");
    db.drop_db().await;
}

#[tokio::test]
async fn url_in_another_allowlisted_bucket_is_read_from_that_bucket() {
    let host_prefix = format!("s3://{HOST_BUCKET}/maps/");
    let (db, app, config) = app(&[(
        "GEO_ALLOWED_SOURCE_PREFIXES",
        &format!("{PREFIX},{host_prefix}"),
    )])
    .await;
    // The host's bucket, reached with the server's own S3 settings.
    let mut host_config = config.clone();
    host_config.s3.bucket = Some(HOST_BUCKET.to_string());
    let host_store = s3_store(&host_config);
    ensure_bucket(&config, HOST_BUCKET).await;
    let key = "maps/nairobi_wards_sample.geoparquet";
    put_test_object(
        &host_config,
        key,
        &testdata("nairobi_wards_sample.geoparquet"),
    )
    .await;

    let url = format!("{host_prefix}nairobi_wards_sample.geoparquet");
    let (res, body) = send(&app, post_url(&url, "vector", json!({}))).await;
    assert_eq!(
        res.status(),
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let id = json(&body)["id"].as_str().unwrap().to_string();
    let (_, body) = send(&app, get_with_token(&format!("/v1/datasets/{id}"), TOKEN)).await;
    let d = json(&body);
    assert_eq!(d["managed"], false);
    assert_eq!(d["location"], url);
    assert!(
        keys(&config, &format!("datasets/{id}/")).await.is_empty(),
        "no object may appear under the managed prefix"
    );

    // Deleting the registration leaves the host's object alone.
    let (res, _) = send(
        &app,
        request("DELETE", &format!("/v1/datasets/{id}"), TOKEN),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let src = host_store.list_keys("maps/").await.unwrap();
    assert!(src.iter().any(|k| k == key), "source object must remain");
    db.drop_db().await;
}

#[tokio::test]
async fn guard_refuses_each_unsafe_or_unlisted_url_with_422_and_no_network_call() {
    let (db, app, config) = app(&[]).await;
    let bucket = config.s3.bucket.clone().unwrap();
    let cases = [
        "https://allowed.example.com.evil.net/x.pmtiles",
        "https://data.example.com/data/../x.pmtiles",
        "https://u:p@data.example.com/levdex/x.pmtiles",
        "https://data.example.com/levdex/../x.pmtiles",
        "http://data.example.com/levdex/x.pmtiles",
        "https://elsewhere.example.org/x.pmtiles",
        &format!("s3://{bucket}/tests-other/x.geoparquet"),
        "https://data.example.com/database/x.pmtiles",
        "https://data.example.com/levdex/..\\secret/x.pmtiles",
        "https://data.example.com/levdex/.\t./x.pmtiles",
        "https://data.example.com/levdex/..%5csecret/x.pmtiles",
        &format!("s3://{bucket}/tests/..\\tests-other/x.geoparquet"),
        &format!("s3://{bucket}/tests/.\t./tests-other/x.geoparquet"),
        &format!("s3://{bucket}/tests/..%5ctests-other/x.geoparquet"),
    ];
    for url in cases {
        let (res, body) = send(&app, post_url(url, "vector", json!({}))).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{url}");
        assert_eq!(error_code(&body), "source_not_allowed", "{url}");
    }
    db.drop_db().await;
}

#[tokio::test]
async fn url_kind_cases_are_refused() {
    let (db, app, config) = app(&[]).await;
    let bucket = config.s3.bucket.clone().unwrap();
    let key = "tests/kind-cases.geoparquet";
    put_test_object(&config, key, &testdata("nairobi_wards_sample.geoparquet")).await;
    put_test_object(&config, "tests/notes.txt", b"plain text, not geo").await;
    let good = format!("s3://{bucket}/{key}");
    let (res, body) = send(&app, post_url(&good, "projection", json!({}))).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(&body), "unsupported_kind");
    let (res, body) = send(&app, post_url(&good, "boundary", json!({}))).await;
    assert_eq!(error_code(&body), "unsupported_kind", "{}", res.status());
    let (res, body) = send(&app, post_url(&good, "raster", json!({}))).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(&body), "kind_mismatch");
    let (res, body) = send(
        &app,
        post_url(
            &format!("s3://{bucket}/tests/notes.txt"),
            "table",
            json!({}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(&body), "format_mismatch");
    db.drop_db().await;
}

#[tokio::test]
async fn redirects_are_refused_and_never_followed() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let hits = Arc::new(AtomicUsize::new(0));
    let target_hits = hits.clone();
    let route = axum::Router::new()
        .route(
            "/r",
            axum::routing::get(|| async { axum::response::Redirect::temporary("/target") }),
        )
        .route(
            "/target",
            axum::routing::get(move || {
                let h = target_hits.clone();
                async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    "data"
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, route).await.unwrap() });
    let dir = std::env::temp_dir().join(format!("geo-redirect-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = geo_registry::LoggingFileStore;
    // The fixture server is on 127.0.0.1, a private address, so the test lists it explicitly.
    let allow = geo_net::PrivateSources::parse([addr.to_string()]).unwrap();
    let err: ApiError = fetch::download(
        &format!("http://{addr}/r"),
        &dir.join("x"),
        1 << 20,
        &store,
        &allow,
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, "redirect_refused");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "the redirect target must not be requested"
    );
    std::fs::remove_dir_all(dir).ok();
}

/// A literal private or metadata address is refused with 422 and "private" in the message, even
/// when its prefix is on `GEO_ALLOWED_SOURCE_PREFIXES`: the prefix list grants no exemption.
#[tokio::test]
async fn private_and_metadata_urls_on_the_prefix_list_are_refused_with_422() {
    let db = TestDb::new().await;
    let config = config_with(&[(
        "GEO_ALLOWED_SOURCE_PREFIXES",
        "https://169.254.169.254/,https://10.0.0.1/",
    )]);
    let store = Arc::new(s3_store(&config));
    let app = router_with_pool(config.clone(), db.pool.clone(), store);
    for url in [
        "https://169.254.169.254/latest/meta-data/x.pmtiles",
        "https://10.0.0.1/x.pmtiles",
    ] {
        let (res, body) = send(&app, post_url(url, "vector", json!({}))).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{url}");
        assert_eq!(error_code(&body), "source_private_address", "{url}");
        let msg = json(&body)["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        assert!(msg.contains("private"), "{msg}");
    }
    db.drop_db().await;
}

#[tokio::test]
async fn ttl_and_pinned_are_recorded() {
    let (db, app, _) = app(&[]).await;
    let (res, body) = send(
        &app,
        upload(vec![
            part("ttl_days", "3"),
            part("pinned", "true"),
            file("parcels_sample.geojson", testdata("parcels_sample.geojson")),
        ]),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let id = json(&body)["id"].as_str().unwrap().to_string();
    let d = geo_registry::get(&db.pool, &id).await.unwrap().unwrap();
    assert!(d.pinned);
    assert!(d.expires_at.is_some());
    db.drop_db().await;
}

#[tokio::test]
async fn deleting_an_upload_removes_its_objects_and_expiry_follows_the_same_rules() {
    let (db, app, config) = app(&[]).await;
    let (res, body) = send(
        &app,
        upload(vec![file(
            "parcels_sample.geojson",
            testdata("parcels_sample.geojson"),
        )]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let id = json(&body)["id"].as_str().unwrap().to_string();
    let prefix = format!("datasets/{id}/");
    assert_eq!(keys(&config, &prefix).await.len(), 2, "data and tiles");
    let (res, _) = send(
        &app,
        request("DELETE", &format!("/v1/datasets/{id}"), TOKEN),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(
        keys(&config, &prefix).await.is_empty(),
        "delete must remove both objects"
    );

    // Expiry: an expired, unpinned upload loses its objects too.
    let (_, body) = send(
        &app,
        upload(vec![
            part("ttl_days", "1"),
            file("parcels_sample.geojson", testdata("parcels_sample.geojson")),
        ]),
    )
    .await;
    let id = json(&body)["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE datasets SET expires_at = now() - interval '1 day' WHERE id = $1")
        .bind(&id)
        .execute(&db.pool)
        .await
        .unwrap();
    let store = s3_store(&config);
    let removed = geo_server::expiry::run_once(&db.pool, &store).await;
    assert_eq!(removed, vec![id.clone()]);
    assert!(keys(&config, &format!("datasets/{id}/")).await.is_empty());
    db.drop_db().await;
}
