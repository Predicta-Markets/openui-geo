# Decisions

Decisions taken after the design doc export in `docs/design.md`. Where the two disagree, this file wins. Newest first.

| Date | Decision | Consequence |
| --- | --- | --- |
| 2026-12-19 | DuckDB's `h3` community extension (Apache-2.0, source isaacbrodsky/h3-duckdb) is baked into the geo-server image for HexLayer aggregation. | Loaded at engine start-up next to `spatial`; it is a soft dependency (missing h3 fails only `h3_*` queries, with a clear message). The server never runs INSTALL. The image is pinned to DuckDB v2.0.1. Licence checked against the upstream README and the community registry entry, not against the binary. |
| 2026-12-16 | Hosts compute projections in their own code. geo-server never runs projection methods. | `POST /v1/projections` registers a host-computed file in the projection contract, validates it and returns a dataset ID. The agent tool is `register_projection` (file URL in the contract plus `geometry_ref`), not `run_projection`. There is no projection engine in the image. |
| 2026-12-16 | Hosts supply and maintain their own boundary datasets (counties, wards, ZCTAs). | geo-server ships the boundary catalog format, validation and tooling, not boundary data. Test fixtures carry a small sample only. |
| 2026-12-16 | The host decides what data it sends to its LLM. This layer only renders. | No sample-row redaction logic in geo-server for now; briefs stay short by default. |
| 2026-12-16 | The LLM is any OpenAI-compatible endpoint (vLLM in production). | Tool definitions are exported in OpenAI function format first; Anthropic and MCP formats follow. Tests never call a model. |
| 2026-12-16 | React first. Wrappers for other frameworks come later. | `@predicta-markets/openui-geo` targets React 18+. The map core stays free of OpenUI imports so wrappers stay possible. |
| 2026-12-16 | OpenUI is MIT licensed; our packages are MIT. | `LICENSE` is MIT. Every dependency added must be MIT, BSD, Apache-2.0 or ISC compatible; GADM data is never bundled (non-commercial licence). |
| 2026-12-16 | Ship one npm package and one geo-server Docker image. | Host tools keep their own LLM, RAG and prompting; they install the package and point it at geo-server. |
| 2026-12-16 | Generated files (projections, rasters) live in the host's storage by default and are registered by URL. | geo-server supports both "register by URL" and managed upload. Exploratory projections are registered with a time-to-live and pinned when saved. |
