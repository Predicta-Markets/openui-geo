//! The `reaggregate` agent tool definition (OUG-31) must match the endpoint's request body, in the
//! three shapes hosts use: OpenAI function calling, Anthropic tool use, and MCP.

mod common;

use std::collections::BTreeSet;

use axum::http::StatusCode;
use common::*;
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/tools/reaggregate.json");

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

    let tool: Value = serde_json::from_str(FIXTURE).unwrap();
    assert_eq!(tool["name"], "reaggregate");
    let shapes = [
        ("openai", &tool["openai"]["function"]["parameters"]),
        ("anthropic", &tool["anthropic"]["input_schema"]),
        ("mcp", &tool["mcp"]["inputSchema"]),
    ];
    for (shape, schema) in shapes {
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
    assert_eq!(tool["openai"]["type"], "function");
}
