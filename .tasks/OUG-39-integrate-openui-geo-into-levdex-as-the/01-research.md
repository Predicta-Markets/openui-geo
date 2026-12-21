# Research: OUG-39 Integrate openui-geo into Levdex as the first host

## Ticket
Levdex (repo `levdex`, primary) becomes the first host of openui-geo (repo `openui-geo`): a geographic question in the chat ("Show the budget per county") is answered with a VectorLayer map, legend and table. Levdex's own agent loop calls geo-server tools, the web app renders `geoComponents` next to its own, and a Levdex source table with a county column is registered with geo-server against a host boundary set. No number is typed by the model.

## How it works today
**Levdex (api)**
- `agent/routes.py:58-73` builds the system prompt (`BASE_PROMPT` + harness prompt + `component_prompt(ui_pack)`) and the tool list (`all_tools(...)`).
- `agent/components.py` reads component specs from static JSON (`components/shared.json`, one per UI pack); `PROGRAM_HELP` is the example. Core never imports harness code.
- `agent/tools.py`: core tools are `Tool(name, description, parameters, run)` (`:273`), `all_tools` = core + harness tools (`:1067`), all bound to one study and account, one DB lock. `runtime.py` runs tool calls in parallel, `MAX_STEPS=10`, `TOOL_TIMEOUT=60`; its `FORMAT_FIX_TEXT`/`WRITE_NOW_TEXT` list the allowed components by name (`runtime.py:~55-65`).
- `config.py` `Settings` (pydantic-settings) has `LEVDEX_*` env vars; there is no geo setting. No `httpx` use for an external service in agent yet (only `llm.py` imports `openai`).
- `numbers.py`/`guard.py` find numbers typed in the answer and link them to figures or mark them `typed:`; that blocks sign-off/export.

**Levdex (web)**
- `web/src/harness/useUiPack.ts` returns the shared library (`@levdex/ui` `library`) or a harness pack's; `chat/MessageList.tsx:57` renders `<Renderer response library>`. Each pack calls `createLibrary({components, root:"Stack"})` (`harness-forecast-ui/src/library.ts:30`). `@openuidev/react-lang` is pinned 1.3.0 and zod 4.6.7 in `web/package.json`, matching openui-geo's pinned peer.
- No map, geo or `GeoProvider` code exists. `docs/implementation-plan.md:149` lists "dashboards and maps" as out of scope for the PoC; this card overrides that.

**openui-geo**
- Package is published as `@levdex/openui-geo` (0.3.0, `packages/openui-geo/package.json`), entries `.`, `./core`, `./openui` (`geoComponents`). The ticket says `@predicta-markets/openui-geo`; that name does not exist (`docs/integration.md:21`, `release.yml:116`).
- Image: `ghcr.io/predicta-markets/geo-server:<version>` from `release.yml:166-173`. Build is `server/Dockerfile`; needs PostGIS Postgres, `GEO_SERVER_TOKEN=levdex=<token>`, `GEO_TILE_SIGNING_SECRET`, `GEO_PUBLIC_URL`, `GEO_CORS_ORIGINS` (`docs/integration.md`).
- LLM surface (`docs/llm-surface.md`): `GET /v1/llm/prompt?components=GeoMap,VectorLayer,MapLegend` (plain text, deterministic, ~1.4k chars), `GET /v1/llm/tools?format=openai`, `POST /v1/llm/tools/{name}` (executor; host from bearer token). Tools: `list_datasets`, `describe_dataset`, `run_sql`, `raster_stats`, `spatial_join`, `register_projection` (501). `run_sql` returns ≤20 rows inline, otherwise a derived dataset id; geometry never reaches the model.
- Dataset registration: `POST /v1/datasets` with `{url, kind:"vector", geometry_ref}` (register by `s3://` or `https://` URL; `docs/integration.md` step 3). Boundaries: host supplies them, geo-server only has the catalog format (`docs/decisions.md`, `docs/geographies.md`).
- Browser auth: `GeoProvider` takes `token` or `getToken` (`provider.tsx:63-73`) and sends `Authorization: Bearer`. TileJSON returns HMAC-signed tile URLs (`sign.rs`, `docs/tiles.md:21`). geo-server has one token per host and **no scoped or browser-only token** (`docs/security.md`, `auth.rs`); `docs/integration.md` says to front geo-server with the host's own backend if the token must stay private.
- Example host with the same wiring and a typechecked snippet: `examples/host-app/src/integration/react-setup.tsx`.

## Relevant code
- levdex `api/packages/core/src/levdex/core/agent/{routes,prompt,components,tools,runtime}.py`, `config.py`: where the prompt fragment, tools and settings go.
- levdex `web/src/harness/{registry,useUiPack}.ts`, `web/src/chat/MessageList.tsx`, `web/packages/levdex-ui/src/library.ts`, `web/package.json`: library merge and provider.
- levdex `.arya/compose.yml`, `docs/architecture.md` (dev compose): add geo-server service.
- levdex `web/src/settings/`: settings screen (for the geo-server URL/token in the ticket).
- openui-geo `docs/integration.md`, `docs/llm-surface.md`, `server/crates/geo-server/src/{llm.rs,auth.rs,sign.rs}`, `packages/openui-geo/src/{core/provider.tsx,openui}`.

## Existing pieces to reuse
- geo-server's prompt/tools/executor endpoints as-is (no new geo-llm code); `examples/host-app` integration snippet for the web wiring.
- Levdex's `Tool` dataclass and `core_tools` pattern for wrapping the executor; `Settings` for config; respx for a recorded geo-server in tests.
- The published image and package; `eval/` fixtures in openui-geo show recorded Lang answers for map questions.

## Constraints and risks
- Rule 1 (no typed numbers): geo components take numeric props (zoom, bins, opacity, years) that the model writes in OpenUI Lang; the number finder may flag those as `typed:` and block sign-off. Needs a check of what `numbers.py` scans and either an exemption for geo component props or geo props that are enums/strings. Legend/table values come from datasets, not Facts, so geo map numbers are not Fact-cited figures (rule 2 asks every figure to carry a source): decide how a map's values are labelled (dataset id and routine) rather than faking Facts.
- Rule 3/4: geo tools are core agent tools calling an external service, not a harness; the DB lock and per-study binding do not apply. geo calls must not block drafting.
- Tokens: the host token must stay on the Levdex API. The only browser credential available today is the same host token or the signed tile URL; "scoped token" is not something geo-server can mint. Needs a decision (see open questions).
- Data: a Levdex table (tabular engine, Parquet cached on disk by hash, S3 bucket `levdex`) with a county column must be exported as GeoParquet or Parquet plus `geometry_ref` and registered by URL. geo-server must be able to read Levdex's S3 URL (internal host `rustfs:9000`, not public), and the county boundary set has to be supplied (no boundary data ships with geo-server; GADM is forbidden). A small sample boundary is in openui-geo `testdata/`.
- Versions: the package must match geo-server's contract major.minor (`/v1/version`). pnpm install needs the package from npm (or by path in tests); network is not available in Levdex tests.
- Levdex UI rules: no new colours/fonts in chrome, "ledger/exceptions" never shown; map look stays openui-geo's. New screen/UI needs a mockup check in `web/e2e/screens.spec.ts` (CLAUDE.md); `docs/design/` has no map mockup, but the map itself is a component answer, not a new screen.
- Coordination: other LRVP cards change the agent loop (`runtime.py`, `tools.py`); keep the diff small and additive.
- Two PRs: levdex (main work) and openui-geo (only if a gap is found: e.g. scoped token, docs update that Levdex is integrated).

## Viability
Viability: viable
- Every piece exists in openui-geo today (components, prompt fragment, OpenAI tool definitions, executor, image). Gaps are wiring and two decisions, listed below.
- The Levdex PoC plan lists maps as out of scope (`docs/implementation-plan.md:149`), but this card explicitly asks for it.

Waiting on: none
Unreadable: none

## Environment
Needs a running geo-server (PostGIS + DuckDB spatial/h3) only for a live QA run; unit tests use a recorded geo-server (respx) and `LEVDEX_FAKE_LLM=1`.
Probe: none

## Open questions
- Package name: use `@levdex/openui-geo` (what is published), not `@predicta-markets/openui-geo` from the ticket. Assumed.
- Scoped token: geo-server has no scoped tokens. Assumed default: Levdex API issues the browser the signed-tile flow through a thin Levdex proxy endpoint (or `getToken` returning a short-lived value) so the host token stays server-side; if geo-server must gain a scoped token, that is an openui-geo follow-up.
- Boundary set for the demo county data: use the openui-geo sample boundary from `testdata/` for dev/tests; a real county set is supplied by the deployment.
- Package registry access for `pnpm add` in the Levdex workspace is assumed to work; otherwise use a path or tarball.
