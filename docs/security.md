# Security

This page is the threat model of geo-server: what it protects, what it does not, and the settings an
operator controls. The rules it relies on are enforced by tests, named below.

## Threat model

Three inputs are untrusted, and the server treats them that way everywhere:

1. **Model-written SQL.** A model writes SQL that names datasets by ID. It may be steered by a user
   or by text it reads (prompt injection). Its SQL goes through one guard, runs read-only, and is
   bounded by a row limit, a statement timeout and a planner cost guard (see below).
2. **Host-chosen dataset IDs and tokens.** A host (for example Levdex) names the datasets it reads.
   Every route checks that the token's host owns or was granted the dataset. The permissions matrix
   (`server/crates/geo-server/tests/permissions.rs`) runs every route for two hosts.
3. **Host-registered URLs.** A host registers a dataset or a boundary by URL. geo-server fetches that
   URL, now and on later tile and raster requests. It is an SSRF surface: the URL must not reach
   cloud metadata or internal services.

Out of scope for this page: the browser (CORS is configured by `GEO_CORS_ORIGINS`), the LLM provider,
and the host application. The client package builds each request path from the dataset ID with
`encodeURIComponent` and each query string with `URLSearchParams`, so an ID such as `../x`, `a?b=1`,
`c#frag` or `d&e=f` stays in its path segment. `packages/openui-geo/src/core/client.test.ts` checks
this for the brief, TileJSON, match and code routes.

## Query guard and cost guard

Model-written SQL and the server's own geography queries run through `run_guarded`
(`server/crates/geo-server/src/query.rs`), the one path shared by `/v1/query`, `run_sql` in
`/v1/llm/tools/{name}`, MCP and geography matching.

- **The guard** (`server/crates/geo-query/src/guard.rs`) accepts a single `SELECT`. It folds fullwidth
  characters before it checks the denied function and statement prefixes, refuses function names that
  are not ASCII, and refuses extension loading, file readers (`read_parquet`, `read_csv`, `glob`,
  `read_text`, and their nested forms), `COPY`, and multiple statements. The corpus of malicious and
  bounded statements is in `server/crates/geo-query/tests/guard.rs` (`MALICIOUS`, `BOUNDED`). A
  comment-hidden payload is in `BOUNDED`, so a comment cannot carry a denied call past the guard.
- **The row limit and the timeout** apply to every query: `GEO_QUERY_MAX_ROWS` (default 5000) and
  `GEO_QUERY_TIMEOUT_MS` (default 10000). A result over the row limit is refused with 413 `row_limit`;
  a query over the timeout is cancelled with 504.
- **The estimated-cost guard.** Before a query runs, the engine plans it with `EXPLAIN` (never
  `EXPLAIN ANALYZE`, so nothing runs): DuckDB in `duck.rs`, PostGIS in `pg.rs`. Both run inside the
  same read-only transaction and role as the query, and inside the same timeout. An estimate above
  `GEO_QUERY_MAX_ESTIMATED_ROWS` (default 100000000) is refused with 413 `query_estimate_too_large`.
  An unknown estimate passes, and the timeout is the backstop. The default is high so ordinary queries
  pass. Estimates are not exact: this guard can refuse a valid query and can miss a bad one, so the
  timeout stays the real limit.

## Rate limits

Per-host limits, keyed on the host of the verified token, never on a header the client sends. They
are **off by default** (each value is 0), so upgrading changes nothing for existing hosts. Turn them
on with these variables:

- `GEO_RATE_LIMIT_RPM`: API requests per minute per host. Every request except tiles and `/health`.
- `GEO_RATE_LIMIT_TILE_RPM`: tile requests per minute per host (`/v1/tiles/...`). It has its own
  bucket, so a map pulling tiles does not use up the API bucket. Set it well above the API limit.
- `GEO_RATE_LIMIT_QUERY_SECONDS`: wall-clock seconds of guarded query time per minute per host. It is
  charged after each query returns, in `run_guarded`. A host whose bucket is empty is refused before
  its query runs. Every guarded query path goes through `run_guarded`, so geography matching
  (`geomatch_source.rs`) and the `run_sql` tool are charged to this bucket too.

A refusal is `429` with the error code `rate_limited` and a `Retry-After` header in whole seconds.
`/health` is exempt from all buckets. The limiter runs inside token authentication, so an
unauthenticated request is refused as before and never reaches a bucket. The tests are
`server/crates/geo-server/tests/ratelimit.rs` (the 429, per-host buckets, the separate tile bucket,
`/health`, and defaults off) and the bucket arithmetic in `server/crates/geo-server/src/ratelimit.rs`.

## Permissions matrix

The route table (`server/crates/geo-server/src/app.rs`) declares each route's methods. The permissions
matrix (`tests/permissions.rs`) has one row per (method, path). Host A owns the fixtures; host B must
get 403 or 404 on every resource row, and A must succeed. Host B is always sent first, so a destructive
row cannot hide a leak behind a successful call from A. The test fails when:

- a declared (method, path) has no matrix row (`every_declared_route_has_a_matrix_row`), so a new route
  cannot ship untested;
- a declared method is not routed, since the table declares methods by hand
  (`every_declared_method_is_routed` sends each one and fails on 405 or on an unknown route);
- host B reaches host A's data on any route, including the access paths outside the route table: MCP
  tool calls, the LLM tool route, and tile URLs signed for another host
  (`mcp_and_signed_tile_urls_keep_hosts_apart`).

Creation rows are judged differently: each host may create, and the object it creates must then be
private to its creator.

A PostGIS connection (`GEO_PG_CONNECTIONS`) can be limited to a list of hosts. A host outside the list
gets the same 400 as for an unknown connection, and the check runs before the connection's role is
tried, so a refused host learns nothing about the database. The tests are in
`server/crates/geo-server/tests/postgis_sources.rs`. Tiles and queries check the dataset's owner
against the list again, so removing a host from the list also stops its datasets (see "Per-host scope
of PostGIS connections" below).

Projections (`POST /v1/projections`) have no row yet because that route does not exist. The
completeness test fails when the route lands without one.

## SSRF: fetching host-registered URLs

Every server-side fetch of a host-registered `http(s)` URL goes through one address policy, in the
`geo-net` crate:

- **Allow-list of prefixes.** A URL must start with a `GEO_ALLOWED_SOURCE_PREFIXES` entry. Being on
  that list grants no exemption from the address rules below.
- **Resolve once, check every address.** The host is resolved once. If any address is private,
  loopback, link-local, multicast, unspecified, carrier-grade NAT, or an IPv4 address carried inside
  an IPv6 one (IPv4-mapped, IPv4-compatible, or NAT64 `64:ff9b::/96`), the fetch is refused. IP
  literals are checked without a lookup.
- **Connect to what was checked.** Dataset, boundary and projection fetches resolve with `geo_net::resolve_checked`
  and pin the checked addresses for their one connection (reqwest's `resolve_to_addrs`). Tile fetches
  check each connection's DNS answer: every new connection resolves its host through a checking DNS resolver,
  and connects only to the addresses that passed that check. The open-time check also runs, to give an early,
  clear error; it is not what pins the connection.
- **Redirects are not followed.** A redirect is an error for dataset, boundary and projection
  registration and for tile sources (the tile clients are built with redirects off). Raster reads: see
  the sidecar note below.
- **One opt-in: `GEO_ALLOW_PRIVATE_SOURCES`.** A comma-separated list of `host` or `host:port`
  entries, empty by default. Only a host on this list may resolve to a private address. Every fetcher
  reads the list, so an operator opts in once. Entries are validated at start-up: a scheme, a path,
  userinfo or an invalid port is refused.
- **`s3://` sources** go through the configured S3 endpoint and are not subject to the DNS and
  address check. They reach only that endpoint and the managed-prefix rules in `boundary_fetch.rs`.

Where each rule is applied and tested:

| Path | When the check runs | Test |
| --- | --- | --- |
| Dataset registration by URL (`POST /v1/datasets`) | Before any byte is read | `tests/ingest.rs` (`private_and_metadata_urls_on_the_prefix_list_are_refused_with_422`) |
| Boundary registration by URL | Before any byte is read | `tests/boundaries.rs` (`private_and_metadata_urls_are_refused_for_boundary_registration`) |
| Projection registration (`POST /v1/projections`) | Before any byte is read: the URL rules in `projection_source.rs::check_url`, then the address check in the fetch | `projection_source.rs` unit tests (`the_http_source_refuses_private_addresses` and the `rejects_*` cases) |
| PMTiles tile source (`/v1/tiles/{id}…`) | Every time the source is opened, and on every connection it makes | `crates/geo-tiles` (`checked_resolver_refuses_private_names_and_pins_allowed_ones`, `private_http_locations_are_refused_before_any_connection`); `tests/tile_fetch.rs` (`redirects_are_not_followed_for_pmtiles_sources` counts hits on the redirect target and asserts none) |
| Raster source (`/v1/tiles/{id}/…`, TileJSON) | Every request, before the sidecar is called | `tests/raster.rs` (`private_raster_sources_are_refused_before_the_sidecar_is_called`); the sidecar refuses http(s) sources in `server/raster/tests/test_app.py` (`test_resolve_source_refuses_http_and_gdal_virtual_urls`, `test_https_url_is_rejected_by_the_route`) |
| Zonal statistics sources (`POST /v1/raster/{id}/stats`, the `raster_stats` tool): the raster and the zones | Every request, before the sidecar is called | `tests/raster_stats.rs` (`private_raster_and_zone_sources_are_refused_before_the_sidecar_is_called`) |

The address rules are unit-tested in `crates/geo-net` (`private_loopback_link_local_and_metadata_are_blocked`, and the NAT64 and mapped forms).

### What is not protected

- **DNS rebinding between a check and a later connection.** Dataset, boundary and projection fetches pin the
  checked addresses for their one connection, so a second DNS answer is not used. Tile fetches check
  each connection, so every connection is pinned to the addresses it checked, but two connections can
  see different answers for one name. This residual risk is accepted.
- **Raster http(s) sources are refused by the sidecar, not pinned.** The raster sidecar never gives GDAL an
  http(s) or `/vsicurl/` URL. `validation.resolve_source` refuses every `://` other than an allow-listed
  `s3://` prefix, and refuses any path outside an allowed prefix. So GDAL does not look up a registered
  host, follow its redirects, or connect to it. The tests in `server/raster/tests/test_app.py` are the guard:
  if `resolve_source` is ever loosened to allow http(s), they must fail, and that change must add address
  pinning before it lands. geo-server's `check_source` still resolves http(s) hosts before each raster request;
  that check does not pin the sidecar.
- **Literal hosts that the URL parser accepts in unusual spellings.** The parser normalises IPv4
  spellings (such as decimal or hex forms); a spelling it does not normalise reaches the address
  check as a name, which is then resolved and checked.
- **The operator's own choices.** Anything on `GEO_ALLOW_PRIVATE_SOURCES` is reachable from the
  server, by design.

### Opting in for a private network

Local sources on a private network need an opt-in. For the compose stack, the `.env.example` entry
`GEO_ALLOW_PRIVATE_SOURCES=rustfs:9000` is why `http://rustfs:9000/` sources work. Add a host, or
`host:port`, only when the service is one the server is meant to read from.

## Licence and advisory gates

Dependencies are MIT, BSD, Apache-2.0 or ISC (CLAUDE.md). `server/deny.toml` holds that list exactly,
in SPDX form, for the Rust workspace. A licence that an existing crate needs and the list does not
allow is a per-crate exception in the same file, with its reason in a comment above it. Nothing goes on
the global list to get a crate through. The current exceptions are permissive licences that come in
through a few crates: Unicode-3.0 (the ICU4X family, through `idna`), Zlib (`foldhash`, `zlib-rs`),
CC0-1.0 (`tiny-keccak`), CDLA-Permissive-2.0 (the `webpki` root certificate data) and BSL-1.0
(`xxhash-rust`). CLAUDE.md lists four licences, so a reviewer should confirm these exceptions.

- **Licences (blocking, every pull request).** The `audit` job in `.github/workflows/ci.yml` runs
  `cargo deny check licenses` with cargo-deny pinned to 0.22.3. It is not path-gated, because a new
  licence can arrive with any lock-file change.
- **The gate proves itself.** `server/deny-fixture/` is a crate with `license = "GPL-3.0-only"`,
  excluded from the workspace. The same job runs the licence check against it and fails the run if the
  check accepts it. A green run therefore shows that the gate still refuses copyleft.
- **Advisories.** `cargo deny check advisories`, `pnpm audit --prod` and `pip-audit` (for the raster
  sidecar's exported requirements) run in the `audit` job and report in its summary. They do not block
  pull requests, so a new advisory on an unchanged dependency does not turn an unrelated PR red.
  `.github/workflows/nightly.yml` runs the same three checks and fails the run on any advisory.
- **npm and Python licences are not checked by a tool.** They are reviewed by hand in the pull request
  that adds the package. A licence checker for them is a follow-up.

## Environment variables

| Variable | Default | What it does |
| --- | --- | --- |
| `GEO_SERVER_TOKEN` | required | Host tokens as `host=token` pairs. The host of a verified token is the key for every limit. |
| `GEO_TILE_SIGNING_SECRET` | required | Signs tile URLs. A signed URL names a host and expires after `GEO_TILE_SIG_TTL_SECS`. |
| `GEO_ALLOWED_SOURCE_PREFIXES` | empty | URL and path prefixes a host may register. Grants no address exemption. |
| `GEO_ALLOW_PRIVATE_SOURCES` | empty | `host[:port]` entries that may resolve to private addresses. The SSRF opt-in. |
| `GEO_QUERY_MAX_ROWS` | 5000 | Row limit on every guarded query. |
| `GEO_QUERY_TIMEOUT_MS` | 10000 | Statement timeout on every guarded query. |
| `GEO_QUERY_MAX_ESTIMATED_ROWS` | 100000000 | Planner estimate above which a query is refused with 413. |
| `GEO_RATE_LIMIT_RPM` | 0 (off) | API requests per minute per host. |
| `GEO_RATE_LIMIT_TILE_RPM` | 0 (off) | Tile requests per minute per host, in a separate bucket. |
| `GEO_RATE_LIMIT_QUERY_SECONDS` | 0 (off) | Guarded-query seconds per minute per host. Geography matching is charged here. |
| `GEO_CORS_ORIGINS` | empty | Browser origins allowed to call the API. A `*` entry is refused. |
| `GEO_PG_CONNECTIONS` | empty | Named PostGIS connections for live sources. Each may list `hosts` that can use it (see below). |

### Per-host scope of PostGIS connections

A connection in `GEO_PG_CONNECTIONS` with no `hosts` list is open to every host with a token. That keeps
a single-host deployment working, but on a deployment shared by several hosts it lets any host expose
the database behind the connection as a dataset. Multi-host deployments should set `hosts`, for example
`"hosts": ["levdex"]`. Every listed host must have a token in `GEO_SERVER_TOKEN`, or the server does not
start. A host that is not listed gets the same "not configured" answer as for an unknown connection.

The scope is checked again on every tile, TileJSON and query request, against the host that registered the
dataset. Narrowing a scope therefore also stops datasets registered earlier, and answers them with 503. A
dataset shared by a grant keeps working while its owner is in scope. A query that reads datasets from
several owners is refused as a whole if any owner is out of scope.

## Out of scope and follow-ups

- `/v1/projections` route; true CPU-time accounting; DNS rebinding beyond resolve-once pinning; npm and Python licence checkers.
- Sidecar http(s) support and its address pinning: the sidecar refuses http(s) sources today, so pinning belongs in the card that adds http(s) support there. The tests named in the table above lock in both current behaviours: the sidecar refusal, and tile connections that are pinned and never redirected.
- A raster (COG) dataset registered at an `https://` location passes geo-server's `check_source` but the sidecar refuses it. Register rasters at `s3://` until that gap is closed.
