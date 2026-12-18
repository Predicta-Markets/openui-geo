//! `/mcp`: the same tools, prompt, briefs and errors as the HTTP surface, over a scripted
//! JSON-RPC client. Runs against the run's PostGIS and DuckDB, like the other route tests.
mod common;
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{Kind, NewDataset, Source};
use geo_server::app::Router;
use geo_server::mcp::MCP_BODY_MAX_BYTES;
use serde_json::{Value, json};

fn testdata(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name);
    std::fs::canonicalize(p)
        .unwrap()
        .to_string_lossy()
        .to_string()
}

fn file_dataset(id: &str, owner: &str, file: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind: Kind::Vector,
        source: Source::Duckdb,
        name: id.into(),
        location: testdata(file),
        geometry_ref: None,
        tiles_path: None,
        crs_source: None,
        schema: json!({"columns": []}),
        provenance: json!({}),
        owner_host: owner.into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: None,
        extent: None,
        stats: None,
    }
}

/// Two levdex datasets and one owned by `other`, plus a derived-file directory.
async fn setup() -> (TestDb, Router, PathBuf) {
    let db = TestDb::new().await;
    for (id, owner, f) in [
        ("ds_wards", "levdex", "nairobi_wards_sample.geoparquet"),
        ("ds_stages", "levdex", "stages_sample.geoparquet"),
        ("ds_secret", "other", "nairobi_wards_sample.geoparquet"),
    ] {
        geo_registry::insert(&db.pool, &file_dataset(id, owner, f))
            .await
            .unwrap();
    }
    let dir = std::env::temp_dir().join(format!("geo-mcp-{}", uuid::Uuid::new_v4().simple()));
    let derived = dir.to_string_lossy().to_string();
    let app = router_with_pool(
        config_with(&[("GEO_QUERY_DERIVED_DIR", derived.as_str())]),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    (db, app, dir)
}

async fn cleanup(db: TestDb, dir: PathBuf) {
    db.drop_db().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A JSON-RPC POST to `/mcp`. The Host header is set so the allow-list sees a loopback name.
fn rpc_request(
    token: Option<&str>,
    host: &str,
    id: u64,
    method: &str,
    params: Value,
) -> Request<Body> {
    let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
    let mut b = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("host", host)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream");
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    b.body(Body::from(body)).unwrap()
}

/// The JSON-RPC message in a response: plain JSON, or the data line of an event stream.
fn rpc_body(bytes: &[u8]) -> Value {
    if let Ok(v) = serde_json::from_slice::<Value>(bytes) {
        return v;
    }
    let text = String::from_utf8_lossy(bytes);
    let data = text
        .lines()
        .find_map(|l| l.strip_prefix("data:"))
        .expect("a JSON-RPC message in the response");
    serde_json::from_str(data.trim()).unwrap()
}

/// One JSON-RPC call; the response must be a 200.
async fn mcp(app: &Router, token: &str, method: &str, params: Value) -> Value {
    let (res, body) = send(
        app,
        rpc_request(Some(token), "localhost", 1, method, params),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK, "{method}");
    rpc_body(&body)
}

/// A `tools/call`; returns the result object, which must not be a JSON-RPC error.
async fn mcp_tool(app: &Router, token: &str, name: &str, args: Value) -> Value {
    let v = mcp(
        app,
        token,
        "tools/call",
        json!({"name": name, "arguments": args}),
    )
    .await;
    assert!(v.get("error").is_none(), "{v}");
    v["result"].clone()
}

/// The text of a tool result, parsed.
fn result_json(result: &Value) -> Value {
    json(result["content"][0]["text"].as_str().unwrap().as_bytes())
}

fn http_tool(token: &str, tool: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(format!("/v1/llm/tools/{tool}"))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn tool_calls_over_mcp_give_the_http_results() {
    let (db, app, dir) = setup().await;
    let cases = [
        ("list_datasets", json!({})),
        ("describe_dataset", json!({"id": "ds_wards"})),
        (
            "run_sql",
            json!({"sql": "SELECT pcode, ward_name, geometry FROM ds_wards ORDER BY pcode LIMIT 3"}),
        ),
    ];
    for (name, args) in cases {
        let result = mcp_tool(&app, "tok-levdex", name, args.clone()).await;
        assert_ne!(result["isError"], true, "{name}: {result}");
        let (res, body) = send(&app, http_tool("tok-levdex", name, args)).await;
        assert_eq!(res.status(), StatusCode::OK, "{name}");
        assert_eq!(result_json(&result), json(&body), "{name}");
    }
    cleanup(db, dir).await;
}

#[tokio::test]
async fn two_hosts_one_after_the_other_each_see_only_their_datasets() {
    let (db, app, dir) = setup().await;
    let ids = |result: &Value| -> Vec<String> {
        result_json(result)["datasets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["id"].as_str().unwrap().to_string())
            .collect()
    };
    let levdex = ids(&mcp_tool(&app, "tok-levdex", "list_datasets", json!({})).await);
    let other = ids(&mcp_tool(&app, "tok-other", "list_datasets", json!({})).await);
    let levdex_again = ids(&mcp_tool(&app, "tok-levdex", "list_datasets", json!({})).await);
    assert!(levdex.contains(&"ds_wards".to_string()));
    assert!(!levdex.contains(&"ds_secret".to_string()));
    assert_eq!(other, vec!["ds_secret".to_string()]);
    assert_eq!(levdex, levdex_again);
    cleanup(db, dir).await;
}

#[tokio::test]
async fn missing_or_wrong_tokens_are_rejected_on_mcp() {
    let (db, app, dir) = setup().await;
    let bad_headers: [Option<&str>; 4] =
        [None, Some("Basic x"), Some("Bearer "), Some("Bearer nope")];
    for header in bad_headers {
        let mut req = rpc_request(None, "localhost", 1, "tools/list", json!({}));
        if let Some(h) = header {
            req.headers_mut()
                .insert("authorization", h.parse().unwrap());
        }
        let (res, body) = send(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{header:?}");
        assert_eq!(res.headers()["www-authenticate"], "Bearer", "{header:?}");
        assert_error_shape(&body, "unauthorized");
    }
    cleanup(db, dir).await;
}

#[tokio::test]
async fn tools_list_matches_the_mcp_tool_definitions() {
    let (db, app, dir) = setup().await;
    let listed = mcp(&app, "tok-levdex", "tools/list", json!({})).await;
    let tools = listed["result"]["tools"].as_array().unwrap();
    let (res, body) = send(
        &app,
        get_with_token("/v1/llm/tools?format=mcp", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let expected = json(&body);
    let expected = expected.as_array().unwrap();
    assert_eq!(tools.len(), expected.len(), "a tool was added or dropped");
    for (tool, want) in tools.iter().zip(expected) {
        assert_eq!(tool["name"], want["name"]);
        assert_eq!(tool["description"], want["description"]);
        assert_eq!(tool["inputSchema"], want["inputSchema"]);
        for absent in ["title", "annotations", "outputSchema"] {
            assert!(
                tool.get(absent).is_none(),
                "{absent} set on {}",
                tool["name"]
            );
        }
    }
    cleanup(db, dir).await;
}

#[tokio::test]
async fn failing_calls_give_the_http_error_envelope() {
    let (db, app, dir) = setup().await;
    let cases = [
        ("describe_dataset", json!({"id": "ds_secret"})),
        ("run_sql", json!({"sql": "SELECT * FROM ds_secret"})),
        ("no_such_tool", json!({})),
    ];
    for (name, args) in cases {
        let result = mcp_tool(&app, "tok-levdex", name, args.clone()).await;
        assert_eq!(result["isError"], true, "{name}");
        let (_, body) = send(&app, http_tool("tok-levdex", name, args)).await;
        assert_error_shape(&body, json(&body)["error"]["code"].as_str().unwrap());
        assert_eq!(result_json(&result), json(&body), "{name}");
    }
    cleanup(db, dir).await;
}

#[tokio::test]
async fn prompt_matches_the_prompt_route() {
    let (db, app, dir) = setup().await;
    let got = mcp(
        &app,
        "tok-levdex",
        "prompts/get",
        json!({"name": "geo_map_prompt", "arguments": {"components": "GeoMap,VectorLayer"}}),
    )
    .await;
    let text = got["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    let (res, body) = send(
        &app,
        get_with_token("/v1/llm/prompt?components=GeoMap,VectorLayer", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(text.as_bytes(), body.as_slice());

    let empty = mcp(
        &app,
        "tok-levdex",
        "prompts/get",
        json!({"name": "geo_map_prompt", "arguments": {"components": ""}}),
    )
    .await;
    assert_eq!(empty["error"]["code"], -32602, "{empty}");

    let unknown = mcp(
        &app,
        "tok-levdex",
        "prompts/get",
        json!({"name": "geo_map_prompt", "arguments": {"components": "Nope"}}),
    )
    .await;
    let (res, http_error) = send(
        &app,
        get_with_token("/v1/llm/prompt?components=Nope", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(unknown["error"]["code"], -32602);
    assert_eq!(
        unknown["error"]["message"],
        json(&http_error)["error"]["message"]
    );
    cleanup(db, dir).await;
}

#[tokio::test]
async fn resources_match_the_brief_route_and_keep_other_hosts_out() {
    let (db, app, dir) = setup().await;
    let listed = mcp(&app, "tok-levdex", "resources/list", json!({})).await;
    let uris: Vec<&str> = listed["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["uri"].as_str().unwrap())
        .collect();
    assert!(uris.contains(&"geo://datasets/ds_wards/brief"));
    assert!(!uris.iter().any(|u| u.contains("ds_secret")));

    let read = mcp(
        &app,
        "tok-levdex",
        "resources/read",
        json!({"uri": "geo://datasets/ds_wards/brief"}),
    )
    .await;
    let content = &read["result"]["contents"][0];
    assert_eq!(content["mimeType"], "application/json");
    let (res, body) = send(
        &app,
        get_with_token("/v1/datasets/ds_wards/brief", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        json(content["text"].as_str().unwrap().as_bytes()),
        json(&body)
    );

    // Another host's dataset: the same 403 as HTTP, and none of its brief in the answer.
    let denied = mcp(
        &app,
        "tok-levdex",
        "resources/read",
        json!({"uri": "geo://datasets/ds_secret/brief"}),
    )
    .await;
    let (res, http_denied) = send(
        &app,
        get_with_token("/v1/datasets/ds_secret/brief", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(denied["error"]["data"]["code"], "forbidden");
    assert_eq!(
        denied["error"]["message"],
        json(&http_denied)["error"]["message"]
    );
    let (_, other_brief) = send(
        &app,
        get_with_token("/v1/datasets/ds_secret/brief", "tok-other"),
    )
    .await;
    let brief = json(&other_brief)["brief"].as_str().unwrap().to_string();
    assert!(!denied.to_string().contains(&brief));
    cleanup(db, dir).await;
}

#[tokio::test]
async fn host_allow_list_follows_public_url() {
    // With GEO_PUBLIC_URL, its host is allowed beside localhost; an unrelated Host is refused.
    let app = router_with(config_with(&[(
        "GEO_PUBLIC_URL",
        "https://geo.example.com",
    )]));
    for (host, status) in [
        ("geo.example.com", StatusCode::OK),
        ("localhost", StatusCode::OK),
        ("evil.example", StatusCode::FORBIDDEN),
    ] {
        let (res, _) = send(
            &app,
            rpc_request(Some("tok-levdex"), host, 1, "tools/list", json!({})),
        )
        .await;
        assert_eq!(res.status(), status, "{host}");
    }
    // Without GEO_PUBLIC_URL, the rmcp default stays: loopback only.
    let app = router();
    for (host, status) in [
        ("localhost", StatusCode::OK),
        ("geo.example.com", StatusCode::FORBIDDEN),
    ] {
        let (res, _) = send(
            &app,
            rpc_request(Some("tok-levdex"), host, 1, "tools/list", json!({})),
        )
        .await;
        assert_eq!(res.status(), status, "{host}");
    }
}

#[tokio::test]
async fn request_bodies_above_the_cap_get_413() {
    let app = router();
    let envelope =
        json!({"jsonrpc": "2.0", "id": 1, "method": "ping", "params": {"pad": ""}}).to_string();
    let pad_len = MCP_BODY_MAX_BYTES - envelope.len() + 1;
    let over = json!({"jsonrpc": "2.0", "id": 1, "method": "ping", "params": {"pad": "x".repeat(pad_len)}});
    let (res, _) = send(&app, raw_post(over.to_string())).await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let under = json!({"jsonrpc": "2.0", "id": 1, "method": "ping", "params": {"pad": "x".repeat(pad_len - 2)}});
    assert!(under.to_string().len() <= MCP_BODY_MAX_BYTES);
    let (res, body) = send(&app, raw_post(under.to_string())).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(rpc_body(&body).get("error").is_none());
}

fn raw_post(body: String) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("host", "localhost")
        .header("authorization", "Bearer tok-levdex")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(Body::from(body))
        .unwrap()
}
