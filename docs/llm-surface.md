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
| `GET /v1/version` | Also reports `contract_version`, the major.minor a host's package must match. See [Versioning and releases](versioning.md). |
| `POST /mcp` | The same tools, prompt and briefs over MCP. See [MCP endpoint](#mcp-endpoint). |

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
| `raster_stats` | `raster`, `zones`, `stats`, `band?`, `zone_field?` | Per-zone statistics of one raster band over a boundary or a vector layer (GeoParquet), saved as a table dataset keyed by the zones' code field. The result gives the dataset ID, row count and columns, never rows or geometry. Raster and zones must both be EPSG:4326. Limits in [Zonal statistics](#zonal-statistics). |
| `spatial_join` | `points`, `target`, `aggregates?` | Assigns the points of a file dataset to the areas of a boundary and saves the per-area counts and aggregates as a table dataset. Same as `POST /v1/geographies/spatial-join`; the result adds `kind: "spatial_join"`. A boundary with no geometry copy is refused (422 `boundary_no_geometry`) until the operator backfills it or registers it again. |
| `register_projection` | `name`, `location` | Not available yet: 501. The argument shape is provisional and may change with the projections card. |

Arguments are strict: an unknown field is a 400.

### Formats

- `openai`: `{"type": "function", "function": {"name", "description", "parameters"}}`. Works with any
  OpenAI-compatible endpoint, including vLLM. The definitions validate against a function-calling
  fixture in `testdata/llm/openai-function-tool.schema.json`.
- `anthropic`: `{"name", "description", "input_schema"}`.
- `mcp`: `{"name", "description", "inputSchema"}`.

All three come from one definition list in `server/crates/geo-llm/src/tools.rs`.

## Zonal statistics

`POST /v1/raster/{id}/stats` (the `raster_stats` tool calls the same code) computes, for each zone,
the statistics of one band of a raster dataset: `mean`, `min`, `max`, `sum`, `count`, `p10` and
`p90`. Body: `zones` (a boundary ID or a vector dataset ID), `stats` (one or more of those names,
each once), `band` (default 1) and, for a vector layer only, `zone_field` (the column that holds the
zone code; by default the first string column named `code`, `pcode` or `id`).

- A pixel belongs to a zone when its centre lies inside the polygon. Nodata cells are left out.
- The result is a table dataset registered with the zones' code field as its key, so it joins to a
  boundary or layer on that field and renders as a vector layer through its TileJSON. A boundary
  join is recorded in the dataset's `geometry_ref`. The result is kept for `GEO_QUERY_DERIVED_TTL_DAYS`
  (7 by default) unless the host pins it.
- Raster and zones must both be in EPSG:4326. Nothing is reprojected: a source in another CRS is a 400.
- A vector layer can be zones only when it is a GeoParquet file stored in the managed bucket or on
  an allowed path. A PMTiles layer or a live PostGIS table has no polygon file and is a 400.
- Limits: at most `GEO_RASTER_STATS_MAX_ZONES` zones (5,000 by default; over the limit is 413
  `payload_too_large`, checked before the sidecar is called), a raster of at most 50 million cells
  (413, checked by the sidecar), and `GEO_RASTER_STATS_TIMEOUT_SECS` seconds per run (60 by default;
  504 `timeout`).
- A boundary registered before zone statistics existed has no zone file. Its statistics are a 400
  that asks for a new registration; there is no backfill.

## MCP endpoint

The same tools, prompt and briefs are served over MCP at `/mcp` (Streamable HTTP, JSON responses),
for agents that speak MCP and need no HTTP glue.

- **Auth**: the host's bearer token, as on `/v1`. No token, a malformed `Authorization` header or a
  wrong token is a 401 in the usual error shape with `WWW-Authenticate: Bearer`. Each POST carries
  its own token, so the server keeps no session: it runs in stateless mode and a request's host is
  always the one its token names. The `Host` header is never used for identity.
- **Host allow-list**: DNS-rebinding protection. Loopback names (`localhost`, `127.0.0.1`, `::1`)
  are always allowed. When `GEO_PUBLIC_URL` is set, its host (with its port, if it has one) is
  allowed too. When it is unset, only the loopback names are allowed. Any other `Host` is a 403.
- **Body size**: one POST may carry at most 1 MiB (`MCP_BODY_MAX_BYTES` in `src/mcp.rs`). A larger
  body is a 413 and the call never runs.
- **Tools**: `tools/list` gives the `mcp` tool definitions (`name`, `description`, `inputSchema`).
  `tools/call` runs the same executor as `POST /v1/llm/tools/{name}`, so the results are the same.
  A success is a text content holding the JSON result. A failure is a result with `isError: true`
  whose text is the HTTP error envelope (`{"error": {code, message, detail}}`). An unknown tool
  name is that envelope with code `not_found`.
- **Prompt**: `prompts/list` offers one prompt, `geo_map_prompt`, with one required argument,
  `components` (comma-separated, as in `GET /v1/llm/prompt`). `prompts/get` returns the same text
  as that route, as one user message. Empty or unknown components give the invalid-params error
  (`-32602`) with the same message the HTTP 400 carries.
- **Resources**: `resources/list` gives `geo://datasets/{id}/brief` for each dataset the host may
  read. `resources/read` returns the same JSON body as `GET /v1/datasets/{id}/brief` (the short
  brief), as `application/json`.
- **Errors**: JSON-RPC errors for protocol and resource failures use these codes: `-32001`
  unauthorized, `-32002` resource not found (HTTP 404), `-32003` forbidden (HTTP 403), `-32602`
  invalid params, `-32603` internal. The `data.code` field carries the HTTP error code (for example
  `forbidden`). A cross-host brief read is a 403, the same as HTTP, so the brief's contents never
  appear for another host.
- **Not in OpenAPI**: `/mcp` is not in the document at `/openapi.json`. The route table that builds
  the OpenAPI document has no state, and MCP needs the application state, so `/mcp` is mounted
  beside the table rather than in it. A utoipa path for `/mcp` is a follow-up.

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

## Evaluation

`eval/` asks a host's model 22 geographic questions through these routes and checks the Lang it
writes. Replay in CI needs no model; the live run against a host's endpoint is a manual step. The
seed recordings are synthetic. See [the evaluation README](../eval/README.md).

## Size budget

The reference fragment is GeoMap + VectorLayer + MapLegend. A test in
`server/crates/geo-llm/tests/budget.rs` enforces a budget of 2000 characters.

Measured once, offline, for contract `0.0.0` (taken before the major.minor scheme; the contract is `0.0` now):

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

## Levels (VectorLayer `levels`)

`VectorLayer` takes `levels`: 2 to 4 boundary IDs, coarse to fine, each the parent of the next (for
example `["bnd_ke_adm2_2022", "bnd_ke_adm3_2022"]`). Zoom switches the level with a short cross-fade,
so the model writes one layer and no zoom makes a model call. `dataset` is the data at the finest
level. Coarser levels show values summed up from it, labelled "Rolled up". Those are exact sums of
counts, never estimates, and rates are not rolled up. Projected data, a `filter` on a text column
with a coarse level, and `extraFilter` cannot be combined with `levels` yet.
