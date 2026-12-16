mod common;
use axum::Router;
use axum::body::Body;
use axum::extract::Extension;
use axum::http::{Request, StatusCode};
use axum::middleware;
use axum::routing::get as get_route;
use common::*;
use geo_server::auth::{Authenticator, Host, require_token};
use std::sync::Arc;

#[tokio::test]
async fn bad_credentials_give_401_in_error_shape() {
    let app = router();
    let cases: Vec<Request<Body>> = vec![
        get("/v1/version"),
        Request::builder()
            .uri("/v1/version")
            .header("authorization", "Basic dG9r")
            .body(Body::empty())
            .unwrap(),
        get_with_token("/v1/version", "wrong"),
        Request::builder()
            .uri("/v1/version")
            .header("authorization", "Bearer ")
            .body(Body::empty())
            .unwrap(),
        Request::builder()
            .uri("/v1/version")
            .header("authorization", "tok-levdex")
            .body(Body::empty())
            .unwrap(),
    ];
    for req in cases {
        let (res, body) = send(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(res.headers()["www-authenticate"], "Bearer");
        assert_error_shape(&body, "unauthorized");
        assert!(!String::from_utf8_lossy(&body).contains("tok-levdex"));
    }
}

#[tokio::test]
async fn right_tokens_pass() {
    let app = router();
    for t in ["tok-levdex", "tok-other"] {
        let (res, _) = send(&app, get_with_token("/v1/version", t)).await;
        assert_eq!(res.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn host_name_reaches_the_handler() {
    let cfg = config_with(&[]);
    let auth = Arc::new(Authenticator::new(&cfg.tokens));
    let app: Router = Router::new()
        .route(
            "/v1/whoami",
            get_route(|Extension(Host(h)): Extension<Host>| async move { h }),
        )
        .layer(middleware::from_fn_with_state(auth, require_token));
    let (res, body) = send(&app, get_with_token("/v1/whoami", "tok-other")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body, b"other");
}

#[tokio::test]
async fn open_routes_need_no_token() {
    let app = router();
    for p in ["/health", "/openapi.json", "/docs"] {
        let (res, _) = send(&app, get(p)).await;
        assert_eq!(res.status(), StatusCode::OK, "{p}");
    }
}

#[tokio::test]
async fn unknown_v1_path_is_401_then_404() {
    let app = router();
    let (res, body) = send(&app, get("/v1/nope")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_error_shape(&body, "unauthorized");
    let (res, body) = send(&app, get_with_token("/v1/nope", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_error_shape(&body, "not_found");
}

fn preflight(origin: &str) -> Request<Body> {
    Request::builder()
        .method("OPTIONS")
        .uri("/v1/version")
        .header("origin", origin)
        .header("access-control-request-method", "GET")
        .header("access-control-request-headers", "authorization")
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn cors_allows_listed_origins_only() {
    let app = router_with(config_with(&[("GEO_CORS_ORIGINS", "https://app.example")]));
    let (res, _) = send(&app, preflight("https://app.example")).await;
    assert!(res.status().is_success());
    assert_eq!(
        res.headers()["access-control-allow-origin"],
        "https://app.example"
    );

    let (res, _) = send(&app, preflight("https://evil.example")).await;
    assert!(!res.headers().contains_key("access-control-allow-origin"));

    let (res, _) = send(&router(), preflight("https://app.example")).await;
    assert!(!res.headers().contains_key("access-control-allow-origin"));
}
