# openui-geo

An npm package that extends OpenUI with map components, and one geo-server that holds all server logic behind one base URL. Host tools keep their own LLM, RAG and prompting: they install the package, point it at geo-server, and their model composes maps from dataset IDs. The first host is Levdex.

Read `docs/decisions.md` first (it wins over the design), then `docs/design.md` and `docs/implementation-plan.md`. Work is tracked as cards in Arya project OUG; the card you are working on is the spec.

## Rules (each one is enforced by a test)

1. The model never emits geometry or raw rows. Component data props are a dataset ID or a SQL string, never coordinates.
2. geo-server never computes projections. Hosts compute them; `POST /v1/projections` validates a file against the projection contract and registers it.
3. Model-written SQL runs read-only: SELECT only, a row limit and a timeout, through one guarded function in `server/crates/geo-query`. Nothing else executes SQL from a request.
4. `packages/openui-geo/src/core` never imports `@openuidev/*`; OpenUI registration lives only in `packages/openui-geo/src/openui`.
5. Component Zod schemas are a public contract. `pnpm -C packages/openui-geo schema:check` passes; `contract/` changes need a changeset; a breaking change is a major version.
6. Controls (TimeSlider, ScenarioCompare, LayerControl, filters) never call the LLM.

## Layout

- `packages/openui-geo/`: `@predicta-markets/openui-geo`. TypeScript, React 18, MapLibre GL JS, deck.gl (interleaved), zod 4, `@openuidev/react-lang` as a pinned peer.
  - `src/core/`: map components, layers, controls, `GeoProvider` and the geo-server client. No OpenUI imports.
  - `src/openui/`: `defineComponent` registrations, Zod schemas, descriptions, `geoComponents` export.
  - `contract/components.schema.json`: generated JSON Schema of every component; the public contract.
- `server/`: Cargo workspace for geo-server.
  - `crates/geo-server`: the binary (axum), config, auth, routing, `migrate` and `serve` subcommands.
  - `crates/geo-registry`: dataset registry and boundary catalog (sqlx, PostGIS).
  - `crates/geo-query`: the guarded read-only SQL path (DuckDB over GeoParquet, PostGIS).
  - `crates/geo-tiles`: vector tiles via martin-core; proxies raster tiles to the sidecar.
  - `crates/geo-llm`: briefs, prompt fragment and tool definitions (OpenAI, Anthropic, MCP formats).
  - `migrations/`: sqlx migrations.
- `server/raster/`: Python TiTiler sidecar (uv): COG tiles, colormaps, zonal statistics.
- `examples/host-app/`: Vite React host that renders canned OpenUI Lang fixtures; used for QA and docs.
- `testdata/`: small fixtures (GeoParquet, PMTiles, COG, a sample boundary set, projection files).
- `docs/design/mockups/`: how every component looks. UI work matches these.
- `.arya/`: Arya run setup (`factory.yaml`, `compose.yml`, `Dockerfile`, `checks.sh`).

## Working rules

- The LLM is the host's: any OpenAI-compatible endpoint (vLLM in production). Tests never call a model or the network.
- Schema changes are new sqlx migrations, never edits to old ones.
- Dependencies: MIT, BSD, Apache-2.0 or ISC only. Never add GADM data.
- UI copy: sentence case, plain words, no emoji. Projected values always look different from observed ones (dashed outline, "Projected" tag).
- Conventional commits with the card id, for example `feat(layers): hex layer [OUG-16]`.
- Check what you change: `sh .arya/checks.sh ts|contract|rust|python|docs` (through `ws` in Arya runs).
