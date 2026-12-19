//! Background registration: 202 with a job, polling, host scoping and interrupted jobs.
mod common;
use std::path::PathBuf;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use serde_json::Value;

fn testdata(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name);
    std::fs::read(&p).unwrap()
}

fn upload(name: &str, data: &[u8]) -> Request<Body> {
    let boundary = "jobboundary";
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Request::builder()
        .method("POST")
        .uri("/v1/datasets")
        .header("authorization", "Bearer tok-levdex")
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap()
}

/// Poll a job until it is no longer running (a bounded wait: the conversions are small).
async fn wait_for(app: &geo_server::app::Router, token: &str, job: &str) -> Value {
    for _ in 0..300 {
        let (res, body) = send(app, get_with_token(&format!("/v1/jobs/{job}"), token)).await;
        assert_eq!(res.status(), StatusCode::OK);
        let v = json(&body);
        if v["status"] != "running" {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("job {job} still running after a minute");
}

#[tokio::test]
async fn large_upload_returns_202_and_the_job_succeeds() {
    let db = TestDb::new().await;
    let config = config_with(&[("GEO_ASYNC_THRESHOLD_BYTES", "1")]);
    let app = router_with_pool(
        config.clone(),
        db.pool.clone(),
        std::sync::Arc::new(s3_store(&config)),
    );
    let (res, body) = send(
        &app,
        upload(
            "parcels_sample.geojson",
            &testdata("parcels_sample.geojson"),
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::ACCEPTED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let job = json(&body)["job_id"].as_str().unwrap().to_string();
    assert!(job.starts_with("job_"));

    let v = wait_for(&app, "tok-levdex", &job).await;
    assert_eq!(v["status"], "succeeded", "{v}");
    let ds = v["dataset_id"].as_str().unwrap().to_string();
    assert!(ds.starts_with("ds_"));
    assert!(v["brief"].as_str().unwrap().contains("vector"));
    db.drop_db().await;
}

#[tokio::test]
async fn failed_job_carries_the_gdal_message_and_other_hosts_see_404() {
    let db = TestDb::new().await;
    let config = config_with(&[("GEO_ASYNC_THRESHOLD_BYTES", "1")]);
    let app = router_with_pool(
        config.clone(),
        db.pool.clone(),
        std::sync::Arc::new(s3_store(&config)),
    );
    let (res, body) = send(
        &app,
        upload(
            "broken.geojson",
            b"{\"type\": \"FeatureCollection\", \"features\": [",
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let job = json(&body)["job_id"].as_str().unwrap().to_string();

    let v = wait_for(&app, "tok-levdex", &job).await;
    assert_eq!(v["status"], "failed", "{v}");
    assert_eq!(v["error"]["code"], "conversion_failed");
    assert!(v["error"]["detail"].as_str().unwrap().contains("ERROR"));

    let (res, body) = send(
        &app,
        get_with_token(&format!("/v1/jobs/{job}"), "tok-other"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(json(&body)["error"]["message"], "No such job.");
    db.drop_db().await;
}

#[tokio::test]
async fn running_jobs_are_failed_at_startup() {
    let db = TestDb::new().await;
    geo_registry::jobs::create(&db.pool, "job_stale", "levdex")
        .await
        .unwrap();
    let n = geo_registry::jobs::fail_interrupted(&db.pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
    let job = geo_registry::jobs::get(&db.pool, "job_stale", "levdex")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.status, "failed");
    assert_eq!(job.error.unwrap()["code"], "interrupted");
    db.drop_db().await;
}
