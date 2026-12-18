# Security

This page is the threat model of geo-server and what it does and does not protect. The rules it
relies on are enforced by tests, named below.

## Threat model

Three inputs are untrusted, and the server treats them that way everywhere:

1. **Model-written SQL.** A model writes SQL that names datasets by ID. It may be steered by a user
   or by text it reads (prompt injection). Its SQL is parsed and checked by `geo-query`'s guard,
   run read-only with a row limit, a statement timeout, and now a planner cost guard.
2. **Host-chosen dataset IDs and tokens.** A host (for example Levdex) names the datasets it reads.
   Every route checks that the token's host owns or was granted the dataset. The permissions matrix
   (`crates/geo-server/tests/permissions.rs`) runs every route for two hosts.
3. **Host-registered URLs.** A host registers a dataset or a boundary by URL. geo-server fetches that
   URL, now and on later tile and raster requests. It is an SSRF surface: the URL must not reach
   cloud metadata or internal services.

Out of scope for this page: the browser (CORS is configured by `GEO_CORS_ORIGINS`), the LLM provider,
and the host application.

## SSRF: fetching host-registered URLs

Every server-side fetch of a host-registered `http(s)` URL goes through one address policy, in the
`geo-net` crate:

- **Allow-list of prefixes.** A URL must start with a `GEO_ALLOWED_SOURCE_PREFIXES` entry. Being on
  that list grants no exemption from the address rules below.
- **Resolve once, check every address.** The host is resolved once. If any address is private,
  loopback, link-local, multicast, unspecified, carrier-grade NAT, or an IPv4 address carried inside
  an IPv6 one (IPv4-mapped, IPv4-compatible, or NAT64 `64:ff9b::/96`), the fetch is refused. IP
  literals are checked without a lookup.
- **Connect to what was checked.** Dataset and boundary fetches connect only to the addresses that
  passed (`resolve_to_addrs`). Tile fetches resolve through a checking DNS resolver, so each
  connection goes to addresses that passed that check.
- **Redirects are not followed.** A redirect is an error for dataset and boundary registration and
  for tile sources. Raster reads: see the sidecar note below.
- **One opt-in: `GEO_ALLOW_PRIVATE_SOURCES`.** A comma-separated list of `host` or `host:port`
  entries, empty by default. Only a host on this list may resolve to a private address. The list is
  read by every fetcher, so an operator opts in once. Entries are validated at start-up: a scheme,
  a path, userinfo or an invalid port is refused.
- **`s3://` sources** go through the configured S3 endpoint and are not subject to the DNS and
  address check. They reach only that endpoint and the managed-prefix rules in `boundary_fetch.rs`.

Where each rule is applied and tested:

| Path | When the check runs | Test |
| --- | --- | --- |
| Dataset registration by URL (`POST /v1/datasets`) | Before any byte is read | `tests/ingest.rs` (`private_and_metadata_urls_on_the_prefix_list_are_refused_with_422`) |
| Boundary registration by URL | Before any byte is read | `tests/boundaries.rs` (`private_and_metadata_urls_are_refused_for_boundary_registration`) |
| PMTiles tile source (`/v1/tiles/{id}…`) | Every time the source is opened, and on every connection it makes | `crates/geo-tiles` unit tests; `tests/tile_fetch.rs` |
| Raster source (`/v1/tiles/{id}/…`, TileJSON) | Every request, before the sidecar is called | `tests/raster.rs` (`private_raster_sources_are_refused_before_the_sidecar_is_called`) |

The address rules themselves are unit-tested in `crates/geo-net` (`private_loopback_link_local_and_metadata_are_blocked`, and the NAT64 and mapped forms).

### What is not protected

- **DNS rebinding between a check and a later connection.** Dataset and boundary fetches pin the
  checked addresses for their one connection, so a second DNS answer is not used. Tile fetches check
  on every connection, but a name's answer can still change between two connections.
- **The sidecar's own requests (GDAL).** The raster sidecar gives GDAL the URL. The server checks the
  host before the call, but GDAL does its own DNS lookup, follows redirects itself, and is not pinned.
  A redirect from an allowed host to a private address is not caught. This is open; see Follow-ups.
- **Literal hosts that the URL parser accepts in unusual spellings.** The parser normalises IPv4
  spellings (such as decimal or hex forms); a spelling it does not normalise reaches the address
  check as a name, which is then resolved and checked.
- **The operator's own choices.** Anything on `GEO_ALLOW_PRIVATE_SOURCES` is reachable from the
  server, by design.

### Opting in for a private network

Local sources on a private network need an opt-in. For the compose stack, the `.env.example` entry
`GEO_ALLOW_PRIVATE_SOURCES=rustfs:9000` is why `http://rustfs:9000/` sources work. Add a host, or
`host:port`, only when the service is one the server is meant to read from.

## Out of scope and follow-ups

- Pin addresses and disable redirects for request-time fetches (object_store tiles, GDAL in raster
  sidecar). Tile fetches already refuse redirects and check each connection; the sidecar is not
  changed by this work.
