# Plan: Integrate openui-geo into Levdex as the first host

Levdex's API gets a `geo` capability in core: settings, a client for geo-server, geo tools in the agent loop, the geo prompt fragment, a per-study dataset allowlist, and an authenticated proxy so the host token never reaches the browser. The web app registers `geoComponents` for rendering inside a `GeoProvider` that points at the proxy. A source table with a county column is registered with geo-server and matched to a seeded boundary set. All geo-server calls in tests are recorded (respx) with `LEVDEX_FAKE_LLM=1`.

Decisions (from research open questions, assumed since nobody can answer unattended):
- Package is `@levdex/openui-geo` (what is published), not `@predicta-markets/openui-geo`.
- geo-server has no scoped token. Levdex API proxies `/api/geo/*` (behind Caddy, which strips `/api`; the FastAPI route is `/geo/{path}`) to geo-server, adding the host bearer token; the browser authenticates with its Levdex session. geo-server's `GEO_PUBLIC_URL` is the proxy URL so signed tile URLs go through it. No openui-geo server change.
- Isolation: geo-server checks access per host only, and Levdex has one host token. Levdex therefore keeps a per-study allowlist of geo dataset ids (migration `0021_geo_datasets`), enforced in the tools and the proxy. Shared boundary sets are readable by every study. geo-server per-user scoping is a follow-up.
- Demo boundaries: openui-geo `testdata/` sample set for dev and tests; a real county set is deployment-supplied.
- Map values come from datasets and carry dataset id plus the query as their source; they are not Facts. The model places a Levdex `SourceCard` beside each `GeoMap`. The number linker exemption is narrow: list items and filter values nested under a `GeoMap`, `VectorLayer` or `FeatureTable` call (for example `center`). No blanket numeric-prop rule. Prose figures keep full rule 1 and rule 2 checks.

## Phase 1: Geo settings, study allowlist, client and proxy (levdex, api)
- [ ] Add `LEVDEX_GEO_URL`, `LEVDEX_GEO_TOKEN`, `LEVDEX_GEO_PUBLIC_URL` (all optional; geo is off when URL is unset) to `api/packages/core/src/levdex/core/config.py`.
- [ ] Alembic migration `api/packages/core/src/levdex/core/db/migrations/versions/0021_geo_datasets.py` (after `0020_modelling.py`; do not edit older ones): create table `geo_datasets(id, study_id FK studies, dataset_id, created_at, unique(study_id, dataset_id))`. Its downgrade drops that table and nothing else. Check upgrade and downgrade on the `postgres` service.
- [ ] `geo/access.py`: `record(study_id, dataset_id)`, `allowed_ids(study_id)`, `refused(study_id, ids)` returning the ids not on the study's list, and `dataset_ids_in_sql(sql)` pulling every `ds_[A-Za-z0-9_]+` token. Boundary ids (`bnd_…`) are not checked: the shared seeded set is allowed for all studies.
- [ ] `geo/client.py` (httpx, bearer token added server-side, timeout just under the runtime's 60 s `TOOL_TIMEOUT`): prompt, tools, execute, register dataset, match, read boundaries.
- [ ] `geo/routes.py`: streaming proxy at `/geo/{path}`. Forward only these, and return 404 for everything else before any upstream call:
  - `GET /v1/version`
  - `GET /v1/datasets/{id}` and `GET /v1/datasets/{id}/brief`
  - `GET /v1/tiles/{id}` and `GET /v1/tiles/{id}/{z}/{x}/{y}`
  - `POST /v1/query`
  - `GET /v1/boundaries` and `GET /v1/boundaries/{id}/codes`
  Every forwarded call needs the Levdex session and an `X-Levdex-Study` header naming a study of that account. Every dataset id in the path, or every `ds_` token in the SQL body, must be on that study's list, otherwise 403 with no upstream call. Signed tile URLs (`sig` and `exp` query parameters present) pass without a session, because the signature is the check. Never forward the client's `Authorization` header. Wire it in `app.py`.
- [ ] Tests `api/tests/core/geo/test_client.py` and `test_proxy.py` with respx:
  - token added server-side and client Authorization never forwarded
  - 404 when geo is off
  - refused paths (`POST /v1/datasets`, `POST /v1/boundaries`, `POST /v1/projections`, `/v1/llm/*`, `POST /v1/datasets/{id}/pin`, `DELETE /v1/datasets/{id}`) return 404 and respx records zero calls
  - study B asking for study A's dataset (path or SQL `FROM ds_…`) returns 403 and records zero calls
  - a signed tile without a session passes; an unsigned call without a session returns 401
Checks: `ws sh .arya/checks.sh ruff`, `ws uv run --directory api pytest -q tests/core/geo`

## Phase 2: Agent loop: geo prompt, tools and number rule (levdex, api)
- [ ] `geo/service.py`: `geo_prompt()` fetches `GET /v1/llm/prompt?components=GeoMap,VectorLayer,MapLegend,FeatureTable` (cached per process). Append Levdex's own rules to it: place a `SourceCard` (dataset id and query) directly after each `GeoMap`; do not quote map values in prose.
- [ ] `geo/service.py`: `geo_tools(study_id)` wraps `GET /v1/llm/tools?format=openai` as core `Tool`s named `geo_<name>`. `register_projection` is left out (it returns 501, and hosts compute projections). `run` strips the `geo_` prefix and forwards to `POST /v1/llm/tools/{name}`, under the 60 s `TOOL_TIMEOUT`. Results return to the model unchanged apart from the name. A geo error comes back as a tool error and never fails the turn, and geo failures never block drafting.
- [ ] Isolation in tools: `geo_list_datasets` results are filtered to the study's list. `geo_describe_dataset`, `geo_run_sql`, `geo_spatial_join` and `geo_raster_stats` return a tool error, with no upstream call, when they name an id not on the list (for SQL, every `ds_` token). Any id a tool returns (a derived dataset from `run_sql` over 20 rows, a spatial join id) is recorded with `geo/access.py` `record` for the study.
- [ ] In `agent/routes.py` append the fragment to `system` and the tools to `all_tools` when geo is on. A name clash with a core tool raises at startup. Add the geo component names to the lists in `agent/runtime.py` (`FORMAT_FIX_TEXT`/`WRITE_NOW_TEXT`). Keep the diff additive.
- [ ] Number exemption in `agent/numbers.py` (`_link_program`, around line 256): skip numbers that are list items or filter values nested under a `GeoMap`, `VectorLayer` or `FeatureTable` call. Nothing else changes.
- [ ] Tests in `api/tests/core/agent/test_typed_numbers.py`:
  - `GeoMap` with `center` gives no `typed:` id
  - `VectorLayer` with a numeric filter gives no `typed:` id
  - a number in a `Text` beside the map is still linked or marked
  - a list under a non-geo call is still marked
- [ ] Tests `api/tests/core/agent/test_geo_tools.py` (recorded geo-server, `LEVDEX_FAKE_LLM=1`): the fake LLM calls `geo_run_sql` through the recorded server; the tool error path; a cross-study id is refused with no upstream call; a name clash raises at startup; the geo prompt contains the `SourceCard` rule and the canned map answer carries a `SourceCard`.
Checks: `ws uv run --directory api pytest -q tests/core/geo tests/core/agent/test_geo_tools.py tests/core/agent/test_typed_numbers.py`, `ws sh .arya/checks.sh ruff`

## Phase 3: Register county data (levdex, api, compose)
- [ ] A dev seed script under `api/scripts/` (not the model) registers the boundary set with `POST /v1/boundaries`, using openui-geo `testdata/nairobi_counties_sample.geoparquet` as the multipart `file`. It prints the boundary id it gets back. No `LEVDEX_GEO_BOUNDARY_REF` setting is added.
- [ ] `geo/service.py`: `register_table(study_id, table, column, boundary_id)` writes the source table as Parquet to `s3://levdex/geo/<hash>.parquet`, then:
  - `POST /v1/datasets` with `{url, kind:"table", ttl_days}` (no `geometry_ref` field, since the URL branch ignores it)
  - `POST /v1/geographies/match` with `{dataset, column, target: boundary_id}`, which sets `geometry_ref` on the join
  Record the source and join ids with `geo/access.py` `record`. Idempotent per study by hash. Triggered from a core tool `register_geo_table(table, column)` so the model can offer a map.
- [ ] Show that the demo table's county codes match the boundary `pcode`s (`KE047A`/`KE047B`): the match response in the test must return those codes.
- [ ] `docker-compose.yml`: add a `geo-server` service (`ghcr.io/predicta-markets/geo-server:0.3.0`) and a PostGIS service on the same network as `rustfs`. Set `GEO_DATABASE_URL`, `GEO_TILE_SIGNING_SECRET`, the S3 endpoint and bucket (`GEO_S3_ENDPOINT_URL=http://rustfs:9000`, `GEO_S3_BUCKET=levdex`) and the key variables named in `server/README.md`, `GEO_ALLOWED_SOURCE_PREFIXES=s3://levdex/geo/`, `GEO_CORS_ORIGINS`, and a browser-reachable `GEO_PUBLIC_URL` that points at the Levdex proxy. Build `GEO_SERVER_TOKEN=levdex=…` from an environment variable. No literal secrets in the file. Add the `LEVDEX_GEO_*` env to the Levdex service. Do not touch `.arya/`.
- [ ] Tests with respx, using responses shaped like `docs/api.md` (`POST /v1/datasets` at line 162, `POST /v1/geographies/match` at line 260, `MatchRequest` at line 704): assert the call sequence (register dataset, then match), the bodies, and that a second call with the same hash makes no new registration.
- [ ] Manual step, not in unit tests: with the compose stack running, register the seeded table and confirm the map has shapes. State in the PR that live QA is still expected.
Checks: `ws uv run --directory api pytest -q tests/core/geo`, `ws sh .arya/checks.sh python`

## Phase 4: Web: map components in the chat (levdex, web)
- [ ] `pnpm -C web add @levdex/openui-geo` to the shared UI package (`web/packages/levdex-ui`), pinned to the version matching geo-server 0.3.0; if the registry is unreachable use a tarball and say so in the PR.
- [ ] `web/packages/levdex-ui/src/components/Stack.tsx`: widen the children union and `STACK_CHILDREN` with `GeoMap` and `FeatureTable` only, not layers or controls.
- [ ] Keep the other geo components out of `shared.json` on purpose, so geo-server's fragment is the only geo prompt and studies with geo off see no geo components. The generator's input excludes `geoComponents`; regenerate `shared.json` (`pnpm gen:components`). Update `web/packages/levdex-ui/src/spec.test.ts` to assert exactly that choice.
- [ ] `web/packages/levdex-ui/src/library.ts`: export the rendering library with `...geoComponents` (from `@levdex/openui-geo/openui`) so the chat can render geo blocks. The prompt source stays the generated shared library.
- [ ] Forecast and research packs are out of scope: their `Stack`s do not gain `GeoMap`. Say so in the PR.
- [ ] Wrap the chat in `web/src/chat/` above `MessageList` with `GeoProvider endpoint={`${API_URL}/geo`}`, and a `fetch` that sets `credentials: "include"` and adds the `X-Levdex-Study` header for the current study. No token in the web app.
- [ ] Vitest:
  - the `GeoMap` program validates under `Stack`
  - a canned OpenUI Lang answer (from openui-geo `eval/`, VectorLayer + MapLegend + FeatureTable + SourceCard) parses and renders with a mocked geo client
  - no request carries a token or an `Authorization` header
- [ ] Check that Levdex chrome adds no new colours or fonts, and that copy is sentence case with no "ledger" or "exceptions". No new screen, so no `web/e2e/screens.spec.ts` entry; run `pnpm -C web run e2e` to confirm the existing screens still match.
Checks: `ws pnpm -C web test`, `ws pnpm -C web typecheck`, `ws sh .arya/checks.sh web`

## Phase 5: Docs in openui-geo (openui-geo)
- [ ] `docs/integration.md`: add "Levdex as host": the proxy pattern for the token, `GEO_PUBLIC_URL` set to the proxy, and the package name. No contract change, so no changeset.
Checks: `ws sh .arya/checks.sh docs` (run in that repo)

## Out of scope
- A scoped or browser-only geo-server token, a map theme prop, projections (`register_projection` is 501), a real county boundary set, new Levdex screens or mockups, and the forecast and research packs' `Stack`s.
- Follow-up for the PR: per-user or per-tenant dataset scoping in geo-server (the Levdex allowlist covers the PoC).
- Follow-up for the PR: deleting geo datasets and S3 copies when a Levdex study or source is deleted (`ttl_days` bounds it for now).

## Risks
- Number finder flags geo numeric props as `typed:` and blocks sign-off; mitigated by the geo-prop exemption plus a test, and by preferring string/enum props in the prompt fragment.
- The tool list from geo-server clashes with or confuses Levdex's own tools (e.g. `run_sql`); mitigated by prefixing names with `geo_` when wrapping and mapping back on execute.
- Map values are not Facts, so rule 2 (source on every figure) is only met by dataset id and query; mitigated by showing the dataset id and query in the map's source line, and noted in the PR for a person to confirm.
- The proxy streams tiles through the Levdex API and adds load; mitigated by streaming with httpx and keeping geo off unless configured.
- geo-server cannot read Levdex's internal S3 host (`rustfs:9000`) or its dependencies are unavailable in dev; mitigated by compose putting both on one network with the same bucket credentials. Live QA needs a running geo-server and is not covered by unit tests.
- `@levdex/openui-geo` may not be installable here (registry access); mitigated by tarball fallback, stated in the PR.
- Other LRVP cards edit `runtime.py`/`tools.py`; mitigated by small additive diffs and rebasing before the PR.

## Review responses
- Changes asked, all applied: proxy at `/geo/{path}` with an explicit path allowlist and refusal tests; per-study allowlist migration `0021_geo_datasets` with tool and proxy filtering and an A/B test; `FeatureTable` replaces `DataTable`; the number exemption is limited to list items and filter values under geo calls; tool prefixing and timeout stated; boundary seeded first, table registered with `kind:"table"` and matched through `POST /v1/geographies/match`; compose settings from env; Stack widened with `GeoMap` and `FeatureTable` only; `spec.test.ts` updated; follow-ups listed.
- Risk decisions R1, R2, R3 and R5 are mitigated in Phases 1 to 4. R4, R6 and R7 are accepted, and the plan is unchanged for them.
- Risk R3 says "the map's source line", but no openui-geo component draws a source line. The plan realises it as a `SourceCard` the model places beside each `GeoMap` (Phase 2 prompt rule and test). The Risks line is kept word for word.
- Added beyond the architect's list: `X-Levdex-Study` header so the proxy knows which study's allowlist applies (the browser request carries no study id otherwise), and `register_projection` left out of the wrapped tools.
- Trade-off left as asked: with geo off, the shared prompt's `Stack` child list still names `GeoMap` and `FeatureTable`, because the list is fixed in `shared.json`. The Phase 4 Vitest covers that a `Stack` without geo children still validates. A model naming a geo block when geo is off gets a render error for that block, not a failed turn.
