# Architect decision

Verdict: revise

## Reasons
- This is round two. The revised plan made every change from round one:
  - a per-study allowlist (`0021_geo_datasets`, add-only, with a downgrade that drops only that table)
  - a proxy path allowlist with refusal tests
  - `FeatureTable` instead of `DataTable`
  - a narrow number exemption
  - `geo_` tool prefixes and the timeout
  - the boundary seed, `kind:"table"` registration and the match step
  - the compose settings, the `Stack` choice and the follow-ups

  The two questions that were escalated (data isolation, and map values under rules 1 and 2) were decided in round one and the plan follows those decisions. A person doesn't need to see this again.
- `0020_modelling.py` is still the newest migration, so `0021` is the right number.
- Checking the proxy design against geo-server turned up four gaps. Each is small to fix, but each would leak data or break the map, so this goes back as revise instead of approve:
  1. **Signed tiles bypass every check.** geo-server's `auth.rs:137` says "A bearer header decides alone; a signature is only tried when there is none". The plan adds the host token server-side and lets signed tile URLs through without a session. If the proxy adds the bearer to those requests, anyone, even without signing in, can send any `?sig=x&exp=y` and read tiles of any dataset as Levdex, because geo-server never checks the signature. The signature binds the dataset id, expiry and host (`sign.rs:11`), so it is safe only if geo-server is the one that checks it.
  2. **Case-sensitive `ds_` matching misses some SQL.** geo-server's guard lower-cases names before it resolves them (`guard.rs:187`), so `FROM DS_ABC` reads `ds_abc`. The plan's `ds_[A-Za-z0-9_]+` pattern is case-sensitive and would let that SQL past the allowlist.
  3. **`POST /v1/query` has more than SQL.** The body also carries a `datasets` array and a `materialize` flag (`packages/openui-geo/src/core/client.ts:139-146`, `server/crates/geo-server/src/query.rs:35`). The plan checks only the SQL. `materialize: true` from a browser writes a new derived dataset that no study has on its list.
  4. **The TileJSON path is wrong.** The component fetches `/v1/tiles/{id}.json` (`client.ts:159,174`; `auth.rs` `tile_path_id`). The plan allowlists `/v1/tiles/{id}`, so the map would get a 404.
- The number exemption is buildable as planned. `_link_program` (`agent/numbers.py:237-275`) already skips everything under a `Fact` call by walking the stack, and the geo exemption can use the same pattern.
- No `[L-...]` lesson applies. They all cover run retries, image repairs and flaky tests, not proxies, permissions or plan scope.

## Risk decisions
- R1 accept: the plan already narrows the exemption to values nested under `GeoMap`, `VectorLayer` or `FeatureTable` and tests all four cases. Implement it the way `_link_program` already skips `Fact`: skip any `str` or `num` token that has a geo call anywhere on its stack. That also covers string cells in nested filter lists, which the `cell` path would otherwise rewrite.
- R2 accept: the plan already covers the `geo_` prefix, stripping it before execute, a startup error on a name clash, the 60 s timeout and geo errors returned as tool errors.
- R3 accept: the plan uses a model-placed `SourceCard` (dataset id and query) after each `GeoMap`, required by the prompt and checked by a test. Map values are dataset-sourced, not Facts, as decided in round one. The rule goes in the PR description.
- R4 accept: streaming through httpx is enough for a PoC, and geo is off unless `LEVDEX_GEO_URL` is set.
- R5 accept: the plan now lists every geo-server setting, all read from env, and states that live QA is a manual step.
- R6 accept: the tarball fallback, stated in the PR, is enough.
- R7 accept: the diffs are small and additive, and the plan rebases before the PR.

## Changes asked
- Phase 1 proxy, signed tiles: a request that has no Levdex session and carries `sig`, `exp` and `host` goes upstream with **no** `Authorization` header, so geo-server checks the signature itself. Only add the host bearer token on requests that have a session and passed the study allowlist. Add these tests:
  - a sessionless signed tile request reaches respx with no `Authorization` header
  - a sessionless request with a bogus `sig` is forwarded without a token, and geo-server's 401 is passed back
- Phase 1 `geo/access.py`, `dataset_ids_in_sql`: match `ds_[A-Za-z0-9_]+` case-insensitively and lower-case each id before comparing. Test that `FROM DS_<A's id>` from study B is refused with no upstream call.
- Phase 1 proxy, `POST /v1/query`:
  - Check every id in the body's `datasets` array against the study's list, as well as the `ds_` tokens in the SQL.
  - Refuse with 403 any body where `materialize` is true. The browser never creates datasets; only the server-side tools do, and they record what they create.
  - Test both.
- Phase 1 proxy path allowlist: allow `GET /v1/tiles/{id}.json` (the TileJSON path the client uses) as well as `GET /v1/tiles/{id}/{z}/{x}/{y}`, and apply the study allowlist to the id in both. Test that the `.json` path is forwarded.
- Phase 2, tools: `geo_run_sql` gets the same checks as the proxy (case-insensitive `ds_` tokens and any `datasets` argument). It may pass `materialize` on, but must `record` any dataset id that comes back.

## Escalate
None.
