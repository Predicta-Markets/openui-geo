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
            name: "raster_stats",
            description: "Compute per-zone statistics of one raster band over zones: a boundary, \
or a vector layer stored as GeoParquet, for example the mean rainfall per ward. The raster and \
the zones must both be in EPSG:4326. The result is saved as a table dataset keyed by the zones' \
code field, with its ID, row count and columns, and joins to the boundary or layer on that field. \
Returns no rows and no geometry; use run_sql on the saved dataset to read the values.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "raster": {
                        "type": "string",
                        "description": "Raster dataset ID, for example ds_rainfall"
                    },
                    "zones": {
                        "type": "string",
                        "description": "Boundary ID, for example bnd_ke_adm3_2022, or a vector dataset ID"
                    },
                    "stats": {
                        "type": "array",
                        "minItems": 1,
                        "uniqueItems": true,
                        "items": {
                            "type": "string",
                            "enum": ["mean", "min", "max", "sum", "count", "p10", "p90"]
                        },
                        "description": "Statistics to compute for each zone"
                    },
                    "band": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Band number, from 1 (default)"
                    },
                    "zone_field": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Vector zones only: the column that holds the zone code. Not needed for a boundary."
                    }
                },
                "required": ["raster", "zones", "stats"],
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
        ToolSpec {
            name: SPATIAL_JOIN,
            description: "Assign each point of a dataset to one area of a boundary and count or \
aggregate the points per area. The result is a table dataset keyed by the boundary's code, which a \
map can use directly. Points must be a file dataset in EPSG:4326. A point on a shared edge counts \
once, in the lower-coded area. Points outside every area are reported in the summary, not dropped.",
            parameters: spatial_join_parameters(),
        },
    ];
    v.sort_by(|a, b| a.name.cmp(b.name));
    v
}

/// The spatial join tool's name.
pub const SPATIAL_JOIN: &str = "spatial_join";

/// The aggregate functions `spatial_join` accepts. Kept in step with `geo_query::join::AggFn` by
/// a test in geo-server.
pub const AGGREGATE_FUNCTIONS: [&str; 4] = ["count", "sum", "mean", "max"];

/// The JSON Schema of the `spatial_join` arguments. It mirrors the body of
/// `POST /v1/geographies/spatial-join`; a test in geo-server checks that the two match. The model
/// names datasets and boundaries by ID only, never geometry or rows.
pub fn spatial_join_parameters() -> Value {
    json!({
        "type": "object",
        "properties": {
            "points": {
                "type": "string",
                "description": "The ID of a points dataset, for example ds_stages_2026"
            },
            "target": {
                "type": "string",
                "description": "The ID of a boundary, for example bnd_ke_adm3_2022"
            },
            "aggregates": {
                "type": "array",
                "description": "What to aggregate per area. Leave empty for a point count only.",
                "items": {
                    "type": "object",
                    "properties": {
                        "column": {
                            "type": "string",
                            "description": "A column of the points dataset"
                        },
                        "fn": {
                            "type": "string",
                            "enum": AGGREGATE_FUNCTIONS,
                            "description": "count counts non-null values; sum, mean and max need a numeric column"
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
