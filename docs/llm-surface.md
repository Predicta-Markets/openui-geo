# LLM surface

geo-server gives a host's LLM the map components and the geo tools. The host keeps its own model,
prompts and retrieval; it calls these routes and forwards tool calls. All routes sit under `/v1/llm`
and need the host's bearer token, like every `/v1` route.

## Routes

| Method and path | What it returns |
| --- | --- |
| `GET /v1/llm/prompt?components=GeoMap,VectorLayer,MapLegend` | Plain text: a syntax line, one line per component, then the rules. `X-Contract-Version` names the component contract it was built from. |
| `GET /v1/llm/tools?format=openai` | A JSON array of tool definitions, sorted by name. `format` is `openai` (default), `anthropic` or `mcp`. Any other value is a 400. |
| `POST /v1/llm/tools/{name}` | The result of one tool call. The body is the tool's arguments as JSON. |
| `GET /v1/version` | Also reports `contract_version`. |

Unknown component names, an empty `components` list, and unknown formats are 400s in the usual
error shape. Unknown tool names are 404s. `register_projection` answers 501 until the projections
card lands.

The same inputs always give the same bytes (components sorted, names de-duplicated, no timestamps),
so a host can cache the prompt fragment as a prompt prefix.

## Tools

| Name | Arguments | What it does |
| --- | --- | --- |
| `list_datasets` | `kind?`, `host?` | Datasets the caller owns or was granted, with one-line briefs. No rows. |
| `describe_dataset` | `id`, `detail?` (`short` or `full`) | The short brief, or the full brief with schema, statistics and up to 10 stored sample rows. Runs no query. |
| `run_sql` | `sql` | One read-only SELECT over datasets. See the result rules below. |
| `register_projection` | `name`, `location` | Not available yet: 501. The argument shape is provisional and may change with the projections card. |

Arguments are strict: an unknown field is a 400.

### Formats

- `openai`: `{"type": "function", "function": {"name", "description", "parameters"}}`. Works with any
  OpenAI-compatible endpoint, including vLLM. The definitions validate against a function-calling
  fixture in `testdata/llm/openai-function-tool.schema.json`.
- `anthropic`: `{"name", "description", "input_schema"}`.
- `mcp`: `{"name", "description", "inputSchema"}`.

All three come from one definition list in `server/crates/geo-llm/src/tools.rs`.

## Host scoping and auth

The host is taken from the bearer token, never from the arguments. The executor passes that host to
every registry and query call. A host sees only the datasets it owns or has been granted: a
`describe_dataset` or `run_sql` on another host's dataset is a 403, and `list_datasets` leaves it
out. The cross-host test in `server/crates/geo-server/tests/llm_tools.rs` covers all three.

## `run_sql` results

Results are short by design. The model never gets geometry or a long table.

- **At most 20 rows**: returned inline as `{"kind": "rows", "columns", "rows", "row_count",
  "geometry_columns_left_out", "summary"}`. Geometry columns are left out of the rows and named in
  `geometry_columns_left_out` and in the summary. No WKB or coordinates reach the model.
- **More than 20 rows, file dataset** (DuckDB): the whole result is written as a derived dataset and
  the answer is `{"kind": "dataset", "dataset_id", "row_count", "expires_at", "summary"}`. This holds
  above `GEO_QUERY_MAX_ROWS` too.
- **More than 20 rows, PostGIS**: PostGIS results cannot be written as datasets, so no rows are
  returned. The answer is `{"kind": "over_limit", "message": "Result over 20 rows; add a LIMIT or
  aggregate."}`. The model should add a `LIMIT` or an aggregate and run the query again.
- **Rejected or failed queries** (a write, a second statement, an unknown dataset, a timeout) are
  error responses in the usual shape, not results.

The inline limit is `min(20, GEO_QUERY_MAX_ROWS)`. Every `run_sql` call goes through the same guarded
path as `POST /v1/query` (`run_guarded` in `server/crates/geo-server/src/query.rs`). The executor runs
no SQL of its own.

## Size budget

The reference fragment is GeoMap + VectorLayer + MapLegend. A test in
`server/crates/geo-llm/tests/budget.rs` enforces a budget of 2000 characters.

Measured once, offline, for contract `0.0.0`:

| Measure | Value |
| --- | --- |
| Characters | 1440 |
| Tokens, `o200k_base` (tiktoken 0.14.0) | 351 |
| Tokens, `cl100k_base` (tiktoken 0.14.0) | 353 |
| Approximate, characters / 4 | 360 |

The measurement used a throwaway script outside the repository. No tokenizer is a dependency of the
server or the package. Re-measure when the reference fragment changes by a large amount.

## Known limits

- Props are listed required first, in the order the contract gives them (which is the order a
  positional call uses), then optional props alphabetically. The contract sorts object keys, so the
  declaration order of optional props is not kept. A positional call that uses an optional prop may
  need that order checked against the component's definition.
