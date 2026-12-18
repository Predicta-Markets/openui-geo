//! The model's `spatial_join` tool must match the endpoint: same argument names, and the same
//! aggregate functions the endpoint accepts.
mod common;

use geo_llm::tools::{AGGREGATE_FUNCTIONS, spatial_join_parameters};
use geo_query::join::AggFn;
use geo_server::geographies::{AggregateRequest, SpatialJoinRequest};
use serde_json::{Value, json};

fn sorted_keys(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

#[test]
fn tool_arguments_are_the_request_fields() {
    let req = SpatialJoinRequest {
        points: "ds_p".into(),
        target: "bnd_b".into(),
        aggregates: vec![AggregateRequest {
            column: "c".into(),
            func: "sum".into(),
        }],
    };
    let wire = serde_json::to_value(&req).unwrap();
    let schema = spatial_join_parameters();
    assert_eq!(sorted_keys(&wire), sorted_keys(&schema["properties"]));
    let item = &schema["properties"]["aggregates"]["items"];
    assert_eq!(
        sorted_keys(&wire["aggregates"][0]),
        sorted_keys(&item["properties"])
    );
    assert_eq!(
        schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["points", "target"]
    );
}

#[test]
fn the_tool_offers_exactly_the_functions_the_endpoint_accepts() {
    let schema = spatial_join_parameters();
    let offered: Vec<&str> =
        schema["properties"]["aggregates"]["items"]["properties"]["fn"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
    assert_eq!(offered, AGGREGATE_FUNCTIONS.to_vec());
    for f in AGGREGATE_FUNCTIONS {
        AggFn::parse(f).unwrap();
    }
    assert!(AggFn::parse("median").is_err());
    let _ = json!(null);
}
