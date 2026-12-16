# openui-geo: implementation plan

As of 2026-12-16. Arya project OUG (Open UI Geo), repo Predicta-Markets/openui-geo. 8 epics, 5 milestones, 39 cards. The design is in [design.md](design.md); [decisions.md](decisions.md) wins where they differ. Each card on the board is the spec for its work; this file is the map.

## Definition of done

A host tool (first: Levdex) can (1) install one npm package and point it at one geo-server; (2) let its own LLM, given a small prompt fragment and tools, answer geographic questions with maps built from dataset IDs, never coordinates; (3) register projections it computed and explore them by year and scenario without further LLM calls; (4) map messy place names to host-supplied boundaries with review; (5) show rasters with legends and zonal statistics.

## Milestones

- **M1 Static map from a file**: a canned OpenUI Lang answer naming an uploaded GeoParquet dataset renders a correct map in the example host; CI green.
- **M2 LLM integration surface**: a fixed set of real questions, run against an OpenAI-compatible model with only geo-server's fragment and tools, renders valid maps; prompt size recorded.
- **M3 Projections**: a registered projection is explored by year and scenario without further LLM calls.
- **M4 Geographies and rasters**: messy ward names map after review, points join to wards, a COG renders with a colormap and zonal statistics.
- **M5 Open release**: npm package and Docker image published; a new host integrates from the docs in under an hour; Levdex renders openui-geo maps.

## Cards

Blocked-by shows the cards that must be done first. Arya waits on blockers (`respect_blocked_by: true`).

### E1 Foundation and dev environment

| Card | Title | Milestone | Blocked by |
| --- | --- | --- | --- |
| OUG-1 | Monorepo scaffold: pnpm, Cargo and uv workspaces | M1 | none |
| OUG-2 | CI: GitHub Actions for TypeScript, Rust, Python and docs | M1 | OUG-1 |
| OUG-3 | Local dev compose and test fixtures | M1 | OUG-1 |

### E2 geo-server core

| Card | Title | Milestone | Blocked by |
| --- | --- | --- | --- |
| OUG-4 | geo-server skeleton: axum service, config, token auth, OpenAPI | M1 | OUG-1 |
| OUG-6 | Dataset registry: schema, records and tiered briefs | M1 | OUG-4, OUG-3 |
| OUG-8 | Dataset upload and register-by-URL with GDAL conversion | M1 | OUG-6 |
| OUG-9 | Guarded read-only query API (DuckDB and PostGIS) | M1 | OUG-6 |
| OUG-10 | Vector tiles via martin-core (PMTiles, GeoParquet, PostGIS) | M1 | OUG-6 |
| OUG-23 | Live PostGIS sources (tables and functions as datasets) | M4 | OUG-10, OUG-6 |

### E3 Map components (openui-geo)

| Card | Title | Milestone | Blocked by |
| --- | --- | --- | --- |
| OUG-5 | GeoProvider and geo-server client in the npm package | M1 | OUG-1 |
| OUG-7 | GeoMap component, OpenUI registration and contract snapshot | M1 | OUG-5 |
| OUG-11 | Loading and inline error states for maps and layers | M1 | OUG-7 |
| OUG-12 | VectorLayer and MapLegend components | M1 | OUG-7, OUG-10 |
| OUG-13 | PointLayer component (deck.gl, from dataset or SQL) | M1 | OUG-7, OUG-9 |
| OUG-20 | Shared layer props and LayerControl | M2 | OUG-12 |
| OUG-21 | HexLayer component (H3 aggregation by SQL) | M2 | OUG-13 |
| OUG-22 | FeatureTable and map click actions | M2 | OUG-7, OUG-9 |

### E4 LLM integration surface

| Card | Title | Milestone | Blocked by |
| --- | --- | --- | --- |
| OUG-15 | LLM surface: prompt fragment, tool definitions and brief tiers | M2 | OUG-6, OUG-7 |
| OUG-19 | Security hardening: SQL guard corpus, URL allow-list, permissions, limits | M2 | OUG-9, OUG-8, OUG-10 |
| OUG-33 | Evaluation set and prompt-cost measurement | M2 | OUG-15, OUG-21, OUG-14, OUG-22 |

### E5 Projections

| Card | Title | Milestone | Blocked by |
| --- | --- | --- | --- |
| OUG-16 | Projection contract: register, validate, expire and pin | M3 | OUG-8 |
| OUG-26 | TimeSlider component | M3 | OUG-16, OUG-20 |
| OUG-27 | ChangeLayer and projected styling everywhere | M3 | OUG-16, OUG-12 |
| OUG-28 | ScenarioCompare component (swipe and side by side) | M3 | OUG-16, OUG-12 |
| OUG-34 | UncertaintyLayer component | M3 | OUG-27 |

### E6 Reference geographies

| Card | Title | Milestone | Blocked by |
| --- | --- | --- | --- |
| OUG-17 | Boundary catalog for host-supplied reference geographies | M4 | OUG-6 |
| OUG-29 | match_geography tool and GeographyMatchReview component | M4 | OUG-17, OUG-15, OUG-7 |
| OUG-30 | spatial_join tool: points into areas | M4 | OUG-17, OUG-9 |
| OUG-31 | reaggregate tool with weighted crosswalks | M4 | OUG-17, OUG-9 |
| OUG-32 | Switch boundary level by zoom in VectorLayer | M4 | OUG-17, OUG-12 |

### E7 Rasters

| Card | Title | Milestone | Blocked by |
| --- | --- | --- | --- |
| OUG-18 | TiTiler raster sidecar behind geo-server | M4 | OUG-8, OUG-4 |
| OUG-24 | RasterLayer component | M4 | OUG-18, OUG-12 |
| OUG-25 | raster_stats: zonal statistics per area | M4 | OUG-18, OUG-17 |

### E8 Release, docs and first host

| Card | Title | Milestone | Blocked by |
| --- | --- | --- | --- |
| OUG-14 | Example host app with canned OpenUI Lang answers | M1 | OUG-7, OUG-3, OUG-8 |
| OUG-35 | geo-server Docker image: one deployable, one base URL | M5 | OUG-4, OUG-18, OUG-2 |
| OUG-36 | MCP endpoint exposing the geo tools | M5 | OUG-15 |
| OUG-37 | Docs: integration guide, API reference, storage and projection guides | M5 | OUG-15, OUG-14, OUG-16 |
| OUG-38 | Release automation: npm package, GHCR image and schema versioning | M5 | OUG-2, OUG-35, OUG-7 |
| OUG-39 | Integrate openui-geo into Levdex as the first host | M5 | OUG-38, OUG-37, OUG-33 |

## Critical path

OUG-1 → OUG-4 → OUG-6 → OUG-8 → OUG-16 → OUG-27 → OUG-34 (projections), and OUG-1 → OUG-5 → OUG-7 → OUG-15 → OUG-33 → OUG-39 (first host). Server and package work run in parallel from OUG-1.

## Running it with Arya

`.arya/factory.yaml` picks up OUG cards labelled `arya-ready`, respects blocked-by, plans and opens PRs, and leaves merging to a person (`auto_merge: false`). Cards labelled `manual` or `release` are never merged automatically. Changes to `.arya/`, `docs/decisions.md`, `docs/design*`, the component contract, applied migrations, release workflows, `LICENSE` and `.env*` are protected and wait for a person.
