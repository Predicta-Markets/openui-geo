# geo-server

One base URL for datasets, queries, tiles and briefs. This is the skeleton: config, token auth,
the error shape, health, version and OpenAPI. Data endpoints come in later cards.

## Run

From the repository root, through `ws` in Arya runs:

```sh
ws cargo run --manifest-path server/Cargo.toml -- migrate
ws cargo run --manifest-path server/Cargo.toml -- serve
ws curl -s http://localhost:8080/health
ws curl -s -H "Authorization: Bearer $GEO_SERVER_TOKEN" http://localhost:8080/v1/version
```

`migrate` runs `server/migrations`. The first migration does `CREATE EXTENSION IF NOT EXISTS postgis`,
so the database role needs the right to create extensions (a superuser, or a role the database
trusts for postgis). If it does not, `migrate` fails with a message naming the extension.

## Settings

Missing or invalid values stop the process with one message that lists every problem.

| Variable | Default | Notes |
| --- | --- | --- |
| `GEO_SERVER_BIND` | required | For example `0.0.0.0:8080`. |
| `GEO_SERVER_TOKEN` | required | Comma-separated tokens, see below. |
| `GEO_DATABASE_URL` | required | Postgres with PostGIS. |
| `GEO_S3_ENDPOINT_URL`, `GEO_S3_BUCKET`, `GEO_S3_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | unset | Managed storage for boundary tiles, in `GEO_S3_BUCKET` under `boundaries/`. Set the bucket and both keys; without them, registrations that store tiles answer 503. The endpoint is operator configuration and is never taken from a request. |
| `GEO_SCRATCH_DIR` | `$TMPDIR/geo-server` | Work folder for fetched and uploaded boundary files. Each request gets its own folder, removed afterwards. |
| `GEO_BOUNDARY_MAX_BYTES` | `268435456` (256 MiB) | Largest boundary file accepted, by URL or upload. Larger files answer 413. |
| `GEO_INGEST_TIMEOUT` | `600` | Seconds allowed for one boundary fetch, GDAL run or upload. |
| `GEO_RASTER_URL` | unset | Parsed only for now. |
| `GEO_QUERY_MAX_ROWS` | `5000` | |
| `GEO_QUERY_TIMEOUT_MS` | `10000` | |
| `GEO_PROJECTION_TTL_DAYS` | `7` | |
| `GEO_ALLOWED_SOURCE_PREFIXES` | empty | Comma-separated URL prefixes. |
| `GEO_CORS_ORIGINS` | empty | Comma-separated exact origins such as `https://app.example.com`. Empty means no cross-origin access. `*` is rejected. |

Logs are JSON on stdout (`RUST_LOG` sets the level). They carry method, path without the query
string, request id, host, status and latency. Never tokens, headers, bodies or query results.

## Tokens

`GEO_SERVER_TOKEN` is a list with one entry per host: `levdex=<token>,other=<token>`. A bare token
(no `host=` prefix) gets the host name `default`. The entry is split on the first `=` only, so a
token that contains `=` still works when it has a host prefix, but a bare token that contains `=`
is read as `host=token`. Tokens must not contain commas. Use base64url or hex tokens.
Duplicate hosts, duplicate tokens and empty tokens are rejected.

Every `/v1/*` route needs `Authorization: Bearer <token>`. Auth runs before routing, so an unknown
`/v1/...` path answers 401 without a token and 404 with one. `/health`, `/openapi.json` and `/docs`
are open.

## Errors

Every route returns this shape:

```json
{ "error": { "code": "unauthorized", "message": "Missing or invalid token.", "detail": null } }
```

Codes: `unauthorized`, `not_found`, `method_not_allowed`, `bad_request`, `unavailable`, `internal`.

## API description

`GET /openapi.json` is the OpenAPI document; `GET /docs` is a small page that lists the routes
without loading anything from the network.
