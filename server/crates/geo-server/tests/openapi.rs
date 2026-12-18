mod common;
use std::collections::BTreeSet;

use axum::http::StatusCode;
use common::*;
use geo_server::app::route_paths;

#[tokio::test]
async fn openapi_lists_every_route() {
    let (res, body) = send(&router(), get("/openapi.json")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let doc = json(&body);
    assert!(doc["openapi"].as_str().unwrap().starts_with("3."));
    assert_eq!(
        doc["components"]["securitySchemes"]["bearer"]["scheme"],
        "bearer"
    );
    assert!(doc["components"]["schemas"]["ErrorEnvelope"].is_object());
    let documented: BTreeSet<String> = doc["paths"].as_object().unwrap().keys().cloned().collect();
    let registered: BTreeSet<String> = route_paths().into_iter().map(String::from).collect();
    assert_eq!(documented, registered);
}

#[tokio::test]
async fn every_registered_route_exists() {
    let app = router();
    for p in route_paths() {
        let (res, body) = send(&app, get_with_token(p, "tok-levdex")).await;
        // A registered route may still answer 404 for a missing resource, but never "No such route."
        if res.status() == StatusCode::NOT_FOUND {
            let message = json(&body)["error"]["message"].clone();
            assert!(
                message == "No such dataset." || message == "No such job.",
                "{p}: {message}"
            );
        }
    }
}

#[tokio::test]
async fn docs_page_makes_no_external_requests() {
    let (res, body) = send(&router(), get("/docs")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let html = String::from_utf8(body).unwrap();
    assert!(!html.contains("http://") && !html.contains("https://") && !html.contains("//cdn"));
}
