mod common;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use common::*;
use geo_registry::{Dataset, FileStore, Kind, NewDataset, Source};
use serde_json::json;

struct Recording(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl FileStore for Recording {
    async fn remove(&self, d: &Dataset) -> Result<(), String> {
        self.0.lock().unwrap().push(d.id.clone());
        Ok(())
    }
}

fn new(id: &str, owner: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind: Kind::Vector,
        source: Source::Duckdb,
        name: "Nairobi wards".into(),
        location: "s3://openui-geo/wards.geoparquet".into(),
        tiles_path: None,
        geometry_ref: None,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({"columns": [{"name": "pcode", "type": "string"}, {"name": "pop", "type": "bigint", "unit": "people"}]}),
        provenance: json!({}),
        owner_host: owner.into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: Some(12),
        extent: Some(vec![36.65, -1.40, 37.10, -1.15]),
        stats: Some(json!({
            "samples": [{"pcode": "KE04701", "pop": 5}],
            "columns": {"pop": {"min": 1, "max": 9, "mean": 5.0}}
        })),
    }
}

// levdex owns ds_a, other owns ds_b, ds_shared is other's and granted to levdex.
async fn setup() -> (TestDb, geo_server::app::Router, Arc<Recording>) {
    let db = TestDb::new().await;
    for (id, owner) in [
        ("ds_a", "levdex"),
        ("ds_b", "other"),
        ("ds_shared", "other"),
    ] {
        let mut d = new(id, owner);
        d.managed = id == "ds_b";
        geo_registry::insert(&db.pool, &d).await.unwrap();
    }
    geo_registry::grant(&db.pool, "ds_shared", "levdex")
        .await
        .unwrap();
    let store = Arc::new(Recording(Mutex::new(vec![])));
    let app = router_with_pool(config_with(&[]), db.pool.clone(), store.clone());
    (db, app, store)
}

#[tokio::test]
async fn host_cannot_touch_another_hosts_dataset() {
    let (db, app, store) = setup().await;
    for (method, path) in [
        ("GET", "/v1/datasets/ds_b"),
        ("GET", "/v1/datasets/ds_b/brief"),
        ("GET", "/v1/datasets/ds_b/brief?detail=full"),
        ("DELETE", "/v1/datasets/ds_b"),
        ("POST", "/v1/datasets/ds_b/pin"),
    ] {
        let (res, body) = send(&app, request(method, path, "tok-levdex")).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_error_shape(&body, "forbidden");
    }
    // Nothing happened.
    let d = geo_registry::get(&db.pool, "ds_b").await.unwrap().unwrap();
    assert!(!d.pinned);
    assert!(store.0.lock().unwrap().is_empty());
    db.drop_db().await;
}

#[tokio::test]
async fn unknown_id_is_404_and_bad_input_is_400() {
    let (db, app, _) = setup().await;
    let (res, body) = send(&app, get_with_token("/v1/datasets/ds_nope", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_error_shape(&body, "not_found");
    let (res, body) = send(
        &app,
        get_with_token("/v1/datasets/ds_a/brief?detail=huge", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");
    let (res, _) = send(&app, get_with_token("/v1/datasets?kind=blob", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let (res, _) = send(&app, get("/v1/datasets")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    db.drop_db().await;
}

#[tokio::test]
async fn list_shows_own_and_granted_only() {
    let (db, app, _) = setup().await;
    let (res, body) = send(&app, get_with_token("/v1/datasets", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let ids: Vec<_> = json(&body)["datasets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, ["ds_a", "ds_shared"]);
    let (_, body) = send(
        &app,
        get_with_token("/v1/datasets?host=other", "tok-levdex"),
    )
    .await;
    assert_eq!(json(&body)["datasets"].as_array().unwrap().len(), 1);
    let (_, body) = send(
        &app,
        get_with_token("/v1/datasets?kind=raster", "tok-levdex"),
    )
    .await;
    assert!(json(&body)["datasets"].as_array().unwrap().is_empty());
    let (_, body) = send(&app, get_with_token("/v1/datasets", "tok-other")).await;
    assert_eq!(json(&body)["datasets"].as_array().unwrap().len(), 2);
    db.drop_db().await;
}

#[tokio::test]
async fn granted_host_can_read_and_brief_but_not_delete_or_pin() {
    let (db, app, _) = setup().await;
    let (res, body) = send(&app, get_with_token("/v1/datasets/ds_shared", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&body)["owner_host"], "other");
    let (res, _) = send(
        &app,
        get_with_token("/v1/datasets/ds_shared/brief", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    for (m, p) in [
        ("DELETE", "/v1/datasets/ds_shared"),
        ("POST", "/v1/datasets/ds_shared/pin"),
    ] {
        let (res, body) = send(&app, request(m, p, "tok-levdex")).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{m} {p}");
        assert_error_shape(&body, "forbidden");
    }
    db.drop_db().await;
}

#[tokio::test]
async fn brief_defaults_to_short_and_full_has_rows_and_stats() {
    let (db, app, _) = setup().await;
    let (_, body) = send(
        &app,
        get_with_token("/v1/datasets/ds_a/brief", "tok-levdex"),
    )
    .await;
    let v = json(&body);
    let text = v["brief"].as_str().unwrap();
    assert!(text.chars().count() < 300);
    assert!(!text.contains("KE04701"));
    assert!(v.get("samples").is_none());
    let (_, body) = send(
        &app,
        get_with_token("/v1/datasets/ds_a/brief?detail=short", "tok-levdex"),
    )
    .await;
    assert_eq!(json(&body), v);
    let (_, body) = send(
        &app,
        get_with_token("/v1/datasets/ds_a/brief?detail=full", "tok-levdex"),
    )
    .await;
    let f = json(&body);
    assert_eq!(f["samples"].as_array().unwrap().len(), 1);
    assert!(f["stats"]["pop"].is_object());
    db.drop_db().await;
}

#[tokio::test]
async fn owner_can_pin_and_delete() {
    let (db, app, store) = setup().await;
    let (res, body) = send(&app, request("POST", "/v1/datasets/ds_a/pin", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&body)["pinned"], true);
    let (res, _) = send(&app, request("DELETE", "/v1/datasets/ds_a", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(
        store.0.lock().unwrap().is_empty(),
        "unmanaged: no file removal"
    );
    let (res, _) = send(&app, get_with_token("/v1/datasets/ds_a", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // A managed dataset's file is removed too.
    let (res, _) = send(&app, request("DELETE", "/v1/datasets/ds_b", "tok-other")).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(*store.0.lock().unwrap(), ["ds_b"]);
    db.drop_db().await;
}
