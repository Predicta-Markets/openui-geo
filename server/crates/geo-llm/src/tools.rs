//! One source of tool definitions, rendered for OpenAI-compatible function calling, Anthropic
//! tool use and MCP. The definitions describe the geo-server tools; hosts forward a model's
//! tool call to `POST /v1/llm/tools/{name}`.

use serde_json::{Value, json};

/// A tool the model may call. `parameters` is a JSON Schema object.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

/// A wire format for tool definitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `{type: "function", function: {name, description, parameters}}`. Works with any
    /// OpenAI-compatible endpoint, including vLLM.
    OpenAi,
    /// `{name, description, input_schema}`.
    Anthropic,
    /// `{name, description, inputSchema}`.
    Mcp,
}

impl Format {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "openai" => Some(Format::OpenAi),
            "anthropic" => Some(Format::Anthropic),
            "mcp" => Some(Format::Mcp),
            _ => None,
        }
    }
}

/// Every tool, sorted by name, so the rendered output is stable.
pub fn specs() -> Vec<ToolSpec> {
    let mut v = vec![
        ToolSpec {
            name: "list_datasets",
            description: "List the datasets this host owns or was granted, with one-line briefs. \
Returns no rows.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "kind": {
                        "type": "string",
                        "enum": ["vector", "points", "raster", "table", "projection", "boundary"],
                        "description": "Only datasets of this kind"
                    },
                    "host": {
                        "type": "string",
                        "description": "Only datasets owned by this host"
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "describe_dataset",
            description: "Describe one dataset. The short brief is one line. The full brief adds \
the schema, statistics and up to 10 stored sample rows. Runs no query.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "Dataset ID, for example ds_wards_2022"
                    },
                    "detail": {
                        "type": "string",
                        "enum": ["short", "full"],
                        "description": "short (default) or full"
                    }
                },
                "required": ["id"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "run_sql",
            description: "Run one read-only SELECT over datasets. Datasets are tables named by \
their ID, for example FROM ds_wards_2022. Up to 20 rows come back inline, without geometry \
columns. A larger file-dataset result is saved as a new dataset and returns its ID. A larger \
PostGIS result is not returned: add a LIMIT or an aggregate and run it again.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "sql": {
                        "type": "string",
                        "minLength": 1,
                        "description": "One SELECT statement"
                    }
                },
                "required": ["sql"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "match_geography",
            description: "Match the names in one column of a dataset to the codes of a boundary, \
for example ward names to ward codes. The result gives each distinct name a code (matched exactly, \
or a suggestion with a confidence), the best candidates for the rest, and the names that matched \
nothing. Use only the codes in this result; never invent or guess a code, and ask the user about \
names without one. The result is saved as a join dataset with its ID, and the source data is not \
changed.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "dataset": {
                        "type": "string",
                        "description": "Dataset ID with the names, for example ds_stages_sample"
                    },
                    "column": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Column with the names, as declared in the dataset"
                    },
                    "target": {
                        "type": "string",
                        "description": "Boundary ID to match to, for example bnd_ke_adm3_2022"
                    },
                    "parent_scope": {
                        "type": "string",
                        "description": "Only names under this parent code of the boundary"
                    }
                },
                "required": ["dataset", "column", "target"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "reaggregate",
            description: "Move a dataset's values from one geography to another through a \
crosswalk. Counts are summed; rates take an area-weighted mean. The result is estimated: say so \
when you show it. Returns the new dataset ID.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "dataset": {
                        "type": "string",
                        "description": "The dataset ID, for example ds_wards_2022. It must be a file dataset keyed to `from`."
                    },
                    "from": {
                        "type": "string",
                        "description": "The boundary ID the dataset is keyed to now."
                    },
                    "to": {
                        "type": "string",
                        "description": "The boundary ID to move the values to."
                    },
                    "crosswalk": {
                        "type": "string",
                        "description": "A crosswalk ID (cw_...). Omit it to use the area crosswalk for the pair."
                    },
                    "method": {
                        "type": "string",
                        "enum": ["sum", "mean"],
                        "description": "sum for counts; mean for rates (area crosswalks only)."
                    },
                    "columns": {
                        "type": "array",
                        "items": {"type": "string"},
                        "description": "Numeric columns to move. Omit it to move every numeric column except the key."
                    }
                },
                "required": ["dataset", "from", "to", "method"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "register_projection",
            description: "Register a projection that the host computed. geo-server never computes \
projections. Not available yet: the call answers 501.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 120,
                        "description": "Name of the projection, sentence case"
                    },
                    "location": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Location of the projection file, a Parquet file in the projection contract"
                    }
                },
                "required": ["name", "location"],
                "additionalProperties": false
            }),
        },
    ];
    v.sort_by(|a, b| a.name.cmp(b.name));
    v
}

/// One tool in the given format.
pub fn render_one(format: Format, spec: &ToolSpec) -> Value {
    match format {
        Format::OpenAi => json!({
            "type": "function",
            "function": {
                "name": spec.name,
                "description": spec.description,
                "parameters": spec.parameters,
            }
        }),
        Format::Anthropic => json!({
            "name": spec.name,
            "description": spec.description,
            "input_schema": spec.parameters,
        }),
        Format::Mcp => json!({
            "name": spec.name,
            "description": spec.description,
            "inputSchema": spec.parameters,
        }),
    }
}

/// Every tool, sorted by name, in the given format, as a JSON array.
pub fn render(format: Format) -> Value {
    Value::Array(specs().iter().map(|s| render_one(format, s)).collect())
}
