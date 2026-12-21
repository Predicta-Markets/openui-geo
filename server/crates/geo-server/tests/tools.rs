//! The `reaggregate` agent tool definition (OUG-31), as `GET /v1/llm/tools` serves it, must match
//! the endpoint's request body, in the three shapes hosts use: OpenAI function calling, Anthropic
//! tool use, and MCP.

mod common;

use std::collections::BTreeSet;

use axum::http::StatusCode;
use common::*;
use serde_json::Value;

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

#[tokio::test]
async fn the_reaggregate_tool_matches_the_endpoint_request_body() {
    let (res, body) = send(&router(), get("/openapi.json")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let doc = json(&body);
    let request = &doc["components"]["schemas"]["ReaggregateRequest"];
    assert!(
        request.is_object(),
        "ReaggregateRequest is in the OpenAPI document"
    );
    let endpoint_props = keys(&request["properties"]);
    let endpoint_required: BTreeSet<String> = request["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    let mut served = Vec::new();
    for (format, name_at, schema_at) in [
        ("openai", "/function/name", "/function/parameters"),
        ("anthropic", "/name", "/input_schema"),
        ("mcp", "/name", "/inputSchema"),
    ] {
        let (res, body) = send(
            &router(),
            get_with_token(&format!("/v1/llm/tools?format={format}"), "tok-levdex"),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let list = json(&body);
        let tool = list
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t.pointer(name_at) == Some(&Value::from("reaggregate")))
            .unwrap_or_else(|| panic!("{format} lists reaggregate"))
            .clone();
        if format == "openai" {
            assert_eq!(tool["type"], "function");
        }
        served.push((format, tool.pointer(schema_at).unwrap().clone()));
    }
    for (shape, schema) in &served {
        assert_eq!(
            keys(&schema["properties"]),
            endpoint_props,
            "{shape} properties"
        );
        let required: BTreeSet<String> = schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(required, endpoint_required, "{shape} required");
        assert_eq!(
            schema["additionalProperties"], false,
            "{shape} refuses unknown keys"
        );
        assert_eq!(
            schema["properties"]["method"]["enum"],
            serde_json::json!(["sum", "mean"]),
            "{shape} method"
        );
    }
}
