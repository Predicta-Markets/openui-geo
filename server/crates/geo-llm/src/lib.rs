//! Tool definitions the model sees. The model names datasets and boundaries by ID and never
//! emits geometry or rows: the schemas take IDs and aggregate names, and nothing else.
//!
//! Minimal for OUG-30: `spatial_join` only. OUG-15 owns this crate and extends it with briefs and
//! the prompt fragment. The argument schema mirrors `POST /v1/geographies/spatial-join`; a test in
//! geo-server checks that the two match.

use serde_json::{Value, json};

/// The aggregate functions the endpoint accepts. Kept in step with `geo_query::AggFn` by a test
/// in geo-server.
pub const AGGREGATE_FUNCTIONS: [&str; 4] = ["count", "sum", "mean", "max"];

/// The tool's name, the same in every format.
pub const SPATIAL_JOIN: &str = "spatial_join";

const DESCRIPTION: &str = "Assign each point of a dataset to one area of a boundary and count or aggregate the points per area. \
The result is a table dataset keyed by the boundary's code, which a map can use directly. \
Points must be a file dataset in EPSG:4326. A point on a shared edge counts once, in the lower-coded area. \
Points outside every area are reported in the summary, not dropped.";

/// The JSON Schema of the arguments. Mirrors the endpoint's request body.
pub fn spatial_join_parameters() -> Value {
    json!({
        "type": "object",
        "properties": {
            "points": {
                "type": "string",
                "description": "The ID of a points dataset, for example ds_stages_2026."
            },
            "target": {
                "type": "string",
                "description": "The ID of a boundary, for example bnd_ke_adm3_2022."
            },
            "aggregates": {
                "type": "array",
                "description": "What to aggregate per area. Leave empty for a point count only.",
                "items": {
                    "type": "object",
                    "properties": {
                        "column": {
                            "type": "string",
                            "description": "A column of the points dataset."
                        },
                        "fn": {
                            "type": "string",
                            "enum": AGGREGATE_FUNCTIONS,
                            "description": "count counts non-null values; sum, mean and max need a numeric column."
                        }
                    },
                    "required": ["column", "fn"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["points", "target"],
        "additionalProperties": false
    })
}

/// The tool for the OpenAI chat-completions `tools` array (any OpenAI-compatible endpoint, vLLM
/// included).
pub fn openai_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": SPATIAL_JOIN,
            "description": DESCRIPTION,
            "parameters": spatial_join_parameters(),
        }
    })
}

/// The tool for the Anthropic Messages API `tools` array.
pub fn anthropic_tool() -> Value {
    json!({
        "name": SPATIAL_JOIN,
        "description": DESCRIPTION,
        "input_schema": spatial_join_parameters(),
    })
}

/// The tool as an MCP server lists it (`tools/list`).
pub fn mcp_tool() -> Value {
    json!({
        "name": SPATIAL_JOIN,
        "description": DESCRIPTION,
        "inputSchema": spatial_join_parameters(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_carries_the_same_schema_and_name() {
        let params = spatial_join_parameters();
        assert_eq!(openai_tool()["function"]["parameters"], params);
        assert_eq!(anthropic_tool()["input_schema"], params);
        assert_eq!(mcp_tool()["inputSchema"], params);
        assert_eq!(openai_tool()["function"]["name"], SPATIAL_JOIN);
        assert_eq!(anthropic_tool()["name"], SPATIAL_JOIN);
        assert_eq!(mcp_tool()["name"], SPATIAL_JOIN);
    }

    #[test]
    fn the_schema_takes_ids_only() {
        let p = spatial_join_parameters();
        let props = p["properties"].as_object().unwrap();
        assert_eq!(
            props.keys().collect::<Vec<_>>(),
            vec!["aggregates", "points", "target"]
        );
        assert_eq!(p["required"], json!(["points", "target"]));
        assert_eq!(p["properties"]["points"]["type"], "string");
        assert_eq!(p["properties"]["target"]["type"], "string");
    }
}
