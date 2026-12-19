mod common;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use axum::http::StatusCode;
use common::*;
use geo_server::app::route_paths;
use geo_server::openapi::ApiDoc;
use utoipa::OpenApi;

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

/// The geo-server binary that cargo built for this test run. `CARGO_BIN_EXE_*` is not set for this
/// test target here, so look for it in the folders above this test executable (target/<profile>).
fn geo_server_binary() -> PathBuf {
    let exe = std::env::current_exe().expect("the test executable's path");
    let name = format!("geo-server{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .map(|dir| dir.join(&name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("geo-server was not built above {}", exe.display()))
}

/// `geo-server openapi` prints the document GET /openapi.json serves, with no environment at all:
/// the subcommand runs before config is loaded, so it needs no database, token or secret.
#[tokio::test]
async fn openapi_subcommand_prints_the_served_document_with_an_empty_environment() {
    let (res, body) = send(&router(), get("/openapi.json")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let out = Command::new(geo_server_binary())
        .arg("openapi")
        .env_clear()
        .output()
        .expect("run geo-server openapi");
    assert!(
        out.status.success(),
        "geo-server openapi failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(json(&out.stdout), json(&body));
}

/// docs/openapi.json is generated from the code (`geo-server openapi > docs/openapi.json`), so a
/// route or schema change that is not regenerated fails here and in `checks.sh rust`.
#[test]
fn checked_in_openapi_json_matches_the_code() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/openapi.json");
    let checked_in = std::fs::read_to_string(path).unwrap_or_else(|e| {
        panic!("{path}: {e}. Generate it with `geo-server openapi > docs/openapi.json`.")
    });
    let fresh = format!(
        "{}\n",
        serde_json::to_string_pretty(&ApiDoc::openapi()).expect("render the OpenAPI document")
    );
    assert!(
        checked_in == fresh,
        "docs/openapi.json is out of date. Regenerate it from the repository root with: cargo run --manifest-path server/Cargo.toml -p geo-server -- openapi > docs/openapi.json, then run pnpm -C packages/openui-geo docs:gen."
    );
}
