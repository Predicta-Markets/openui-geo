mod common;
use axum::http::StatusCode;
use common::*;

#[tokio::test]
async fn prompt_returns_the_fragment_and_the_contract_version() {
    let (res, body) = send(
        &router(),
        get_with_token("/v1/llm/prompt?components=MapLegend,GeoMap", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "text/plain; charset=utf-8");
    assert_eq!(
        res.headers()["x-contract-version"],
        geo_llm::CONTRACT_VERSION
    );
    let text = String::from_utf8(body).unwrap();
    assert!(text.contains("- GeoMap("));
    assert!(text.contains("- MapLegend("));
    assert!(!text.contains("- VectorLayer("));
}

#[tokio::test]
async fn prompt_is_byte_stable_for_the_same_inputs() {
    let app = router();
    let (_, a) = send(
        &app,
        get_with_token("/v1/llm/prompt?components=GeoMap,VectorLayer", "tok-levdex"),
    )
    .await;
    let (_, b) = send(
        &app,
        get_with_token("/v1/llm/prompt?components=VectorLayer,GeoMap", "tok-other"),
    )
    .await;
    assert_eq!(a, b);
}

#[tokio::test]
async fn prompt_rejects_unknown_and_empty_requests() {
    let app = router();
    let (res, body) = send(
        &app,
        get_with_token("/v1/llm/prompt?components=GeoMap,Nope", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");
    let (res, body) = send(&app, get_with_token("/v1/llm/prompt", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");
}

#[tokio::test]
async fn prompt_sits_behind_the_token_auth() {
    let (res, _) = send(&router(), get("/v1/llm/prompt?components=GeoMap")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn version_reports_the_contract_version() {
    let (res, body) = send(&router(), get_with_token("/v1/version", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&body)["contract_version"], geo_llm::CONTRACT_VERSION);
}
