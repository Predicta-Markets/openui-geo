# Geospatial OpenUI layer: design doc

As of 2026-12-16. Source: the Claude Doc "Geospatial OpenUI layer: design doc" (https://claude.ai/artifact/MoiUeCmhzpbzFti2modGc5). Where this file and `docs/decisions.md` disagree, `docs/decisions.md` wins: it records decisions taken after this export.

## Summary

We will build an open geospatial UI layer for the AI data management tool: a set of map components that an LLM can compose through OpenUI, backed by open data formats and servers. The tool sends the LLM data summaries and prompts; the LLM returns analysis, projections (computed by tools, not by the model) and an OpenUI Lang description of the interface; the tool renders maps from stored datasets.

Three principles drive the design. The model never streams geometry or raw rows, only references to datasets and queries. Numbers people act on are computed by code, never by the model. It ships as one npm package and one server, so another tool integrates it by installing the package and pointing it at the server, while keeping its own LLM workflow.

## Goals and non-goals

Goals:

- LLM-composed maps inside the data management tool: vector, point, hexagon and raster layers, legends and linked tables.
- Render AI projections dynamically: time steps, scenario comparison, change from baseline, uncertainty.
- Interactive without a new LLM call: changing period, scenario or filter is a query on stored data.
- Open for reuse: map core independent of OpenUI, pluggable data sources, agent tools exposed over MCP, permissive licence.
- Open formats only at the boundaries: GeoParquet, PMTiles, Cloud-Optimized GeoTIFF, STAC, standard tile URLs.

Non-goals:

- A desktop GIS or a map editor (drawing and editing features).
- The LLM doing numeric forecasting itself.
- Native mobile map components in the first release (web only; OpenUI's other renderers come later).
- Hosting proprietary basemaps or depending on Mapbox or Google keys.

## Architecture

![Host tools install one npm package and call one geo-server](design/architecture.png)

The host's LLM workflow calls geo-server tools, which compute results and register datasets; the LLM then streams OpenUI Lang naming those dataset IDs. In the browser, the openui-geo components fetch tiles and data for each ID from geo-server, so geometry never passes through the model.

## Deliverables

Two things ship: an npm package that extends OpenUI, and one geo-server that holds all server logic behind a single endpoint. The host tool keeps its own LLM calls, RAG, prompting and conversation workflow.

| Deliverable | What it is | Contains |
| --- | --- | --- |
| `@yourorg/openui-geo` (npm) | Extends OpenUI with map components | Map and projection components (React, MapLibre GL JS, deck.gl); Zod schemas with short descriptions; `GeoProvider` and an HTTP client for geo-server; optional DuckDB-WASM for small local files |
| `geo-server` (one Docker image) | All server logic behind one base URL | Dataset registry and file upload with conversion; vector tiles (Martin core); raster tiles and statistics (TiTiler); read-only query API; projection engine; prompt fragment and tool definitions for the host's LLM; optional MCP endpoint |

Inside geo-server, a Rust service runs the API, registry, vector tiles (Martin's core is usable as a library) and DuckDB queries. TiTiler and the projection engine run as Python processes in the same image, behind the same endpoint. The host sees one base URL and one token.

### Integrating it

1. Run geo-server with an object-storage bucket and, optionally, a PostGIS database.
2. `npm install @yourorg/openui-geo`, add its components to the host's OpenUI library, regenerate the system prompt, and wrap the app in `GeoProvider` with the server URL and a token.
3. Upload or register files: `POST /v1/datasets` returns a dataset ID and a short brief.
4. Add geo-server's prompt fragment to the host's system prompt and its tool definitions to the host's tool list (or connect the MCP endpoint).
5. The host's LLM calls geo-server tools, gets dataset IDs back, and streams OpenUI Lang that names them; the components fetch tiles and data from geo-server.

```tsx
import { createLibrary } from "@openuidev/react-lang";
import { geoComponents, GeoProvider } from "@yourorg/openui-geo";

export const library = createLibrary({ components: [...hostComponents, ...geoComponents], root: "GeoMap" });

<GeoProvider endpoint="https://geo.example.com" token={geoToken}>
  <HostChat library={library} />
</GeoProvider>
```

(Checked against `@openuidev/react-lang` 1.3.0: `createLibrary` takes `{ components, root }`. `geoLibrary({ components })` does the merge for you, and `hostLibrary.extend({ components: { add: geoComponents } })` also works.)

### geo-server API (v1)

| Endpoint | Purpose |
| --- | --- |
| `POST /v1/datasets` | Upload a file or register a URL; converts with GDAL to GeoParquet, PMTiles or COG; returns ID and brief |
| `GET /v1/datasets`, `GET /v1/datasets/{id}/brief?detail=short\|full` | List datasets; tiered briefs for the LLM |
| `POST /v1/query` | Read-only SQL with row limit and timeout; returns rows or a derived dataset ID |
| `POST /v1/projections` | Run a registered projection method; returns a projection dataset ID |
| `GET /v1/tiles/{id}.json`, `/v1/tiles/{id}/{z}/{x}/{y}` | TileJSON and vector or raster tiles |
| `POST /v1/raster/{id}/stats` | Zonal statistics for a raster against a zones dataset |
| `GET /v1/llm/prompt?components=…` | Compact prompt fragment for only the components named |
| `GET /v1/llm/tools?format=openai\|anthropic\|mcp` | Tool definitions in the host's provider format |
| `/mcp` | Optional MCP endpoint exposing the same tools |

### Keeping prompting cheap

geo-server makes the cheap path the default; the host's conversation workflow decides how to use it.

- The prompt fragment carries only the components the host asks for, each with a one-line description.
- Dataset briefs are tiered: a short brief (name, kind, key columns, extent) by default, the full schema and statistics only when the LLM asks through a tool.
- The LLM sends dataset IDs and short SQL, never geometry or rows; tool results return an ID and a one-line summary, not tables.
- Slider, scenario and filter changes query geo-server directly, with no LLM call.
- The prompt fragment is stable across requests, so the host can use its provider's prompt caching.

### Recommended use: storing generated data

Best practice for hosts: keep generated files (projections, new rasters) in the host's own storage and register them with geo-server by URL. geo-server indexes and serves them; it does not need to own the only copy.

1. The host's projection code writes the result as a Cloud-Optimized GeoTIFF (rasters) or GeoParquet (vectors) to the host's bucket.
2. The host calls `POST /v1/datasets` with the URL and metadata (kind, units, period, scenario, method).
3. geo-server returns a dataset ID; the host stores it with its own record and passes it to the LLM.
4. The LLM references the ID in a layer; geo-server tiles the file from the host's bucket.

Why: the host stays the source of truth for backups, permissions, retention and audit, and geo-server stays replaceable. Hosts without their own storage can upload instead, and geo-server keeps the file in managed storage.

The LLM never produces the file itself; code does. Register exploratory projections with a time-to-live and mark them permanent only when the user saves them.

## Data model

Everything a map draws is a registered dataset with an ID; components and the LLM refer to datasets only by that ID.

Dataset registry record:

| Field | Type | Notes |
| --- | --- | --- |
| `id` | string | Stable, e.g. `ds_wards_2024` or `proj_ward_pop_7f3a` |
| `kind` | enum | `vector`, `points`, `raster`, `table`, `projection` |
| `source` | string | Adapter ID: `duckdb`, `postgis`, `titiler`, `pmtiles` |
| `location` | string | Table name, file URL or COG/STAC URL |
| `geometry_ref` | string, optional | For attribute-only datasets: the boundary dataset to join to, and the join key |
| `crs_source` | string | Original CRS, e.g. EPSG:32737 (UTM 37S); data is stored in EPSG:4326 or 3857 |
| `schema` | JSON | Columns, types, units |
| `provenance` | JSON | Who or what produced it: upload, SQL, projection run ID |
| `created_at` | timestamp |  |
| `name`, `owner_host`, `expires_at`, `pinned`, `managed` | | Added in migration 0002: display name, owning host, optional expiry, pin flag, and whether geo-server owns the stored file (only managed files are removed on expiry) |
| `row_count`, `extent`, `stats` | optional | Brief inputs written at registration: row count, `[west, south, east, north]`, and sample rows plus min, max and mean per numeric column. `kind` also allows `boundary` (ID prefix `bnd_`). Another host's read access comes from the `dataset_grants` table. |

Projection results use one long-format contract so every projection component can read any projection:

| Column | Type | Meaning |
| --- | --- | --- |
| `feature_id` | string | Join key into `geometry_ref` (ward code, H3 cell, site ID) |
| `period` | date or int | Year, month or step |
| `scenario` | string | `baseline`, `high`, `low`, or a named scenario |
| `value` | number | Point estimate |
| `low`, `high` | number, optional | Uncertainty interval |
| `is_projected` | boolean | False for observed history, true for model output |
| `method` | string | Projection method and parameters, for display and audit |

## Reference geographies

ADM levels, ZCTAs, census tracts and H3 cells are all treated as one concept: reference geographies with standard codes, held in a boundary catalog in geo-server. Datasets join to them by code, never by name.

Boundary catalog record (extends the dataset registry):

| Field | Example | Purpose |
| --- | --- | --- |
| `id` | `ke_adm3_wards`, `us_zcta_2020` | What datasets and the LLM refer to |
| `code_field`, `code_system` | `pcode` / OCHA P-code; `geoid` / Census GEOID; `h3` | The join key and its standard |
| `level` | ADM0–ADM5, ZCTA, tract, H3 resolution | Where it sits in the hierarchy |
| `parent` | `ke_adm2_constituencies` | Enables rolling values up a level |
| `vintage` | 2020, 2022 | Boundaries change; data joins to the matching version |
| `name_field`, `alt_names` | `ward_name`, alternate spellings | Labels on the map and name matching |
| `source`, `licence` | OCHA COD-AB, geoBoundaries, TIGER/Line | Attribution and legal use |
| `min_zoom`, `max_zoom` |  | Default zoom range when drawn |

Boundaries are loaded once per country and level, preprocessed into vector tiles with simplified geometry for low zooms, and shared by every host using the server.

Tools added to geo-server:

| Tool | Input | Output |
| --- | --- | --- |
| `match_geography` | dataset with a name or code column, target geography | Code per row with a confidence score, plus a list of unmatched rows for the user or LLM to resolve |
| `spatial_join` | point dataset, target geography | New dataset keyed by area code (counts or aggregates per area) |
| `reaggregate` | dataset, from geography, to geography, weight (area or population) | Values moved to the target geography via a crosswalk; the weights used are recorded in provenance |

Crosswalks are stored as weighted tables and cover three cases:

- **ZIP codes to ZCTAs:** ZIP codes are USPS delivery routes, not polygons; ZIP-keyed data is converted to ZCTAs before it can be mapped.
- **Boundary versions:** old units to current ones, such as pre-2013 Kenyan districts to counties.
- **Non-nesting units:** ZCTAs to counties, wards to health-facility catchments.

Crosswalk rules (OUG-31):

- **ZIP codes are delivery routes, not areas.** ZIP-keyed data needs a ZIP-to-ZCTA crosswalk before it can be mapped or reaggregated; the server does not guess one.
- **Weights.** `area` weights are computed by the server from the two boundaries' geometry (`POST /v1/crosswalks` with `weights: "area"`). `population` and `custom` weights are host files of `from_code,to_code,weight` rows. In a file, `weight` is the share of the source code that lands in the target (source-normalised, as in HUD ZIP-to-ZCTA files). The server rejects a source whose shares sum above 1; it never normalises a host's file. Sums below 1 are allowed and the remainder is reported as uncovered.
- **Methods.** `sum` moves counts: each target gets `Σ value × weight`. `mean` moves rates: the area-weighted mean, `Σ value × overlap / Σ overlap`, over sources with a value. `mean` needs overlap areas, so it is refused on file crosswalks in this release; host-supplied rate weights are a follow-up.
- **Estimated contract.** Every reaggregated dataset has `estimated: true` in its schema and provenance, with `method`, `weights`, `crosswalk`, `approximate`, `zoom`, `unmatched` and `uncovered`. Its label is `Estimated (area-weighted)`, `Estimated (population-weighted)` or `Estimated (custom weights)`. Area crosswalks are `approximate: true`: their areas come from boundary tiles at the zoom recorded on the crosswalk, so small units are rougher than the tests suggest.
- **Layers and legends** show the label on any value moved by `reaggregate`. Projected or estimated values always look different from observed ones (see the layer rules above). The map and legend rendering is a follow-up (OUG-12).

Rules:

- The LLM never guesses codes; it calls `match_geography` and shows unmatched rows rather than dropping them.
- Briefs list each available geography in one line (for example `ke_adm3_wards: 1,450 wards, code=pcode, parent=ke_adm2`), so the LLM picks a level by ID at little prompt cost.
- Any value moved by `reaggregate` is labelled on the map and legend as estimated, with the weighting method.
- `VectorLayer` can switch levels by zoom (counties when zoomed out, wards when zoomed in) using the catalog's zoom ranges.
- Each source's licence and version is checked before loading; GADM is excluded by default because its licence restricts commercial use.

## Component API

Each component below is registered with OpenUI; its props are the Zod schema the LLM sees. Data props are always a dataset ID or a SQL string, never inline coordinates.

| Component | Props | Renders with |
| --- | --- | --- |
| `GeoMap` | `center`, `zoom`, `basemap`, `children`: array of layer and control refs (max 8 layers) | MapLibre GL JS, with deck.gl interleaved |
| `VectorLayer` | `dataset`, `colorBy`, `filter`, `label` | MapLibre style layer on vector tiles |
| `PointLayer` | `dataset` or `query`, `radius`, `colorBy` | deck.gl ScatterplotLayer |
| `HexLayer` | `dataset` or `query`, `resolution`, `metric`, `aggregation` | deck.gl H3HexagonLayer |
| `RasterLayer` | `dataset`, `colormap`, `range`, `bandExpression` | MapLibre raster source from TiTiler |
| `TimeSlider` | `dataset`, `periodField`, `autoplay` | Drives every layer bound to that dataset |
| `ScenarioCompare` | `left`, `right` (layer configs), `mode`: split or swipe | Two synced `GeoMap` instances |
| `ChangeLayer` | `dataset`, `baselinePeriod`, `measure`: absolute or percent | MapLibre or deck.gl, diverging ramp |
| `UncertaintyLayer` | `dataset`, `lowField`, `highField`, `style`: fade or hatch, `threshold` (default: the 75th percentile of the areas' relative widths, (high − low) / value) | MapLibre pattern fill (hatch) or white fill with alpha (fade), under ChangeLayer's labels; key in MapLegend |
| `LayerControl` | `layers` (layer ids; default all), `allowReorder`, `showOpacity` | React panel over the map; toggles, opacity and order change locally, no LLM call |
| `MapLegend` | `title`, `scale`, `breaks`, `units`, `layer` (layer id) | React |
| `FeatureTable` | `dataset` or `query`, `columns` | OpenUI table component |

### Layering

Every layer component is a child of `GeoMap`, so one map stacks several layers. The `children` schema accepts only layer and control components; anything else (a table, a chart) is rejected at validation.

Shared props on every layer:

| Prop | Type | Purpose |
| --- | --- | --- |
| `id` | string | Lets legends, sliders, `LayerControl` and click actions refer to this layer |
| `opacity` | number 0–1 | Keeps lower layers visible |
| `visible` | boolean | Initial on/off state; the user changes it through `LayerControl` |
| `order` | number, optional | Overrides draw order |
| `beforeLabels` | boolean | Draws the layer under basemap labels |
| `minZoom`, `maxZoom` | number | Shows detailed layers only at suitable zooms |

Rules:

- Draw order follows the order children are written: first at the bottom, last on top, unless `order` is set.
- MapLibre layers (vector, raster) and deck.gl layers (points, hexagons) share one stack through deck.gl's interleaved mode, so a hex layer can sit under road names.
- A typical stack, bottom to top: raster imagery, boundaries, a projection layer, an uncertainty overlay, labels.
- At most 8 layers per map, enforced by the schema's array length, to keep maps readable and fast.
- When two layers use the same dataset or query, the client fetches it once and shares the result.
- Toggling, reordering or changing opacity is local state; it never calls the LLM or re-queries geo-server.

Shared rules:

- Projected values (`is_projected = true`) always draw with a dashed outline and a "Projected" legend tag.
- Controls (slider, scenario switch, filters) query the stored dataset; they never call the LLM.
- A click on a feature fires an OpenUI action `{ dataset, feature_id, period, scenario }` back to the agent.

## LLM interaction

The LLM decides what to show and which tools to run; it does not compute figures or emit geometry.

What the tool sends the LLM:

- The system prompt generated from the merged OpenUI library (`openui generate`), so the model knows every geo component and its props.
- A short brief per relevant dataset (name, kind, key columns, extent); the full schema, sample rows and statistics only when the LLM asks via describe\_dataset.
- The user's question and the task prompt from the data management workflow.

Agent tools (served by geo-server over HTTP, or through its MCP endpoint):

| Tool | Input | Output |
| --- | --- | --- |
| `list_datasets` | optional filter | IDs, kinds, short descriptions |
| `describe_dataset` | dataset ID | Schema, extent, statistics, sample rows |
| `run_sql` | SQL, dataset IDs | Up to N rows; creates a derived dataset ID when the result is large |
| `run_projection` | dataset, method, horizon, group-by, scenarios | A projection dataset ID in the contract above, plus a short summary |
| `raster_stats` | raster dataset, zones dataset | Zonal statistics as a table dataset |

What the LLM returns: prose explaining the result, then OpenUI Lang that composes components bound to dataset IDs returned by the tools.

Guardrails:

- The renderer validates every component against its Zod schema; an invalid component renders an inline error, not a blank map.
- Dataset IDs in OpenUI Lang must exist in the registry; unknown IDs are rejected before rendering.
- Numbers quoted in the model's prose must come from tool outputs; the UI shows the tool result beside the claim where practical.

## Projection pipeline

A projection is one LLM turn that produces a stored dataset; everything after that is local interaction.

1. The user asks, for example, "Project boda boda registrations per Nairobi ward to 2030, with a high and low scenario."
2. The tool sends the LLM the dataset brief and the geo library prompt.
3. The LLM calls `describe_dataset`, then `run_projection` with method, horizon, group-by `ward_code` and scenarios.
4. `geo-mcp` computes the projection in code (Python or SQL), writes it in the projection contract with observed history included, registers `proj_…`, and returns the ID plus a summary.
5. The LLM streams prose and OpenUI Lang: a `GeoMap` with a `ChangeLayer` and `UncertaintyLayer` on `proj_…`, a `TimeSlider`, a `ScenarioCompare`, a `MapLegend` and a `FeatureTable`.
6. The renderer validates the components, resolves `proj_…` through the registry, joins it to the ward boundaries via `geometry_ref`, and draws.
7. The user drags the slider or switches scenario; components re-query the stored dataset. No LLM call.
8. A click on a ward sends an action to the agent, which can answer with a ward-level chart or a new projection.

Projection methods are a registry of their own (trend, growth rate, imported model output). The LLM picks from that list; it cannot invent a method.

## Security and reliability

Model-written SQL and model-composed UI are untrusted input and are treated that way.

- **SQL:** read-only roles in PostGIS; DuckDB-WASM opened read-only; statement allow-list (SELECT only); row limit and timeout on every `run_sql` and every layer query.
- **Data access:** the registry enforces per-user dataset permissions; the LLM only sees briefs for datasets the user can read.
- **Data sent to the LLM:** summaries and samples only by default; a per-dataset flag blocks sample rows for sensitive data.
- **Rendering:** components validated against Zod schemas; unknown components and dataset IDs rejected; URLs restricted to registered sources.
- **Browser load:** large results are aggregated server-side (H3, bounding box, tiles) before reaching the client.
- **Audit:** every projection dataset records method, parameters, input dataset versions and the conversation turn that created it.

## Alternatives considered

| Option | Why not chosen |
| --- | --- |
| Embed kepler.gl as the map UI | Strong analysis UI, but a fixed app shell; hard for the LLM to compose small, task-specific views, and it carries its own state model |
| LLM returns GeoJSON for the map | Geometry costs far too many tokens, is slow to stream and easy for the model to corrupt |
| LLM returns a JSON map spec of our own | Works, but OpenUI already provides streaming, schema validation, prompt generation and multi-framework renderers |
| LLM computes projections directly | Arithmetic over many rows is unreliable and not auditable |
| Mapbox GL JS or Google Maps | Licence and key costs; MapLibre gives the same rendering model openly |

## Milestones

Each milestone ends with something usable in the data management tool; dates to be set.

1. **M1: Static map from a file.** `openui-geo` with `GeoMap`, `PointLayer`, `MapLegend`; geo-server with dataset upload, registry and GeoParquet queries. Exit: the LLM answers a question with a correct map.
2. **M2: LLM integration surface.** Tool definitions and prompt fragment endpoints, tiered briefs, `/v1/query`; `HexLayer`, `FeatureTable`, click actions. Exit: a fixed test set of real questions renders valid maps.
3. **M3: Projections.** `/v1/projections` with two methods; projection contract; `TimeSlider`, `ChangeLayer`, `UncertaintyLayer`, `ScenarioCompare`. Exit: a projection is created once and explored without further LLM calls.
4. **M4: Live data and rasters.** PostGIS source and vector tiles via Martin core; TiTiler inside geo-server, `RasterLayer`, raster statistics.
5. **M5: Open release.** Published npm package and Docker image, MCP endpoint, docs, licence, and an example host app that integrates both.

## Open questions

- [x] Which licence does OpenUI use? Check the LICENSE file in thesysdev/openui before M1.
- [x] Which LLM provider(s) does the data management tool use, and do they all support tool calls with streaming?
- [x] Which projection methods are needed first, and does any team already have models whose output we import rather than compute?
- [x] What data is too sensitive to send as sample rows to an external LLM?
- [x] Where do boundary datasets (counties, wards) come from, and who maintains them? The integrating host supplies and maintains its own boundaries, registered in the boundary catalog format; this layer only renders them.
- [x] Is the front end React? If not, `geo-core` needs a wrapper for the host framework. React for now; wrappers for other frameworks come later.
- [x] Licence for our packages: MIT or Apache-2.0? MIT.

## References

- [Research notes: a geospatial component library for OpenUI](https://claude.ai/artifact/XFz8AX2nFZHyiSAfMc6LCN)
- [OpenUI](https://www.openui.com/) and its [README](https://raw.githubusercontent.com/thesysdev/openui/main/README.md)
- [OpenUI defineComponent / createLibrary reference (Context7)](https://context7.com/thesysdev/openui)
- [MapLibre newsletter, Aug 2026](https://maplibre.org/news/2026-09-02-maplibre-newsletter-august-2026/)
- [deck.gl v9, OpenJS Foundation](https://openjsf.org/blog/deckgl-v9)
- [Martin tile server](https://docs.rs/crate/martin/1.14.0)
- [TiTiler](https://github.com/developmentseed/titiler)

## Query API notes (`POST /v1/query`)

Body `{ sql, datasets?, format: "arrow" | "json", materialize? }`. The SQL is one `SELECT` (CTEs allowed) over datasets named by ID (`FROM ds_wards_2022`); `geo-query` is the only crate that runs it. Arrow IPC (`application/vnd.apache.arrow.stream`) is the default; geometry columns are WKB with `ARROW:extension:name = geoarrow.wkb`. `json` returns `{columns, geometry_columns, rows, row_count}` with geometry as WKB hex.

- Over the row limit (`GEO_QUERY_MAX_ROWS`) the result is written as a derived dataset and `{dataset_id, row_count, expires_at}` is returned. `materialize: true` always does this; `materialize: false` fails with `row_limit` (413) instead.
- Error codes: `query_rejected` (400), `not_found` (404), `forbidden` (403), `row_limit` (413), `dataset_unsupported_location` (422), `query_timeout` (504, `GEO_QUERY_TIMEOUT_MS`).
- File datasets are read from a local path, or from a local copy the server makes of an `s3://` file; PostGIS datasets use `location = geo_data.<table>` and run as the read-only role `geo_query_ro`. A query cannot mix the two.
- A dataset whose file is at an `s3://` location is copied by the server into `GEO_QUERY_CACHE_DIR` before a query, join or reaggregation reads it ([Storage](storage.md#querying-a-stored-file)); a request never names a path and `httpfs` stays blocked.
- Derived datasets are written under `GEO_QUERY_DERIVED_DIR` (default `./data/derived`), `managed=true`, expiring after `GEO_QUERY_DERIVED_TTL_DAYS`. Each registered boundary also keeps a GeoParquet copy of its polygons in `GEO_BOUNDARY_GEOMETRY_DIR` (default `./data/boundary-geometry`), which spatial joins read. Boundaries registered before this have none: `geo-server backfill-boundary-geometry` builds it from their zones file, and a boundary with no zones file must be registered again. Both directories must sit on a persistent volume, or a container restart loses the copies and the derived results. The DuckDB spatial extension is loaded from `GEO_DUCKDB_EXTENSION_DIR` (see `server/Dockerfile`); `serve` fails at start-up if it is missing. The h3 community extension is loaded from the same directory but is soft: without it `serve` logs a warning and only `h3_*` queries (HexLayer) fail.
