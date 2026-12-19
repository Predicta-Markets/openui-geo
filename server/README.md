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
| `GEO_S3_ENDPOINT_URL`, `GEO_S3_BUCKET`, `GEO_S3_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | unset | Managed storage in `GEO_S3_BUCKET`: dataset files under `datasets/`, boundary tiles under `boundaries/`. Setting the bucket requires both keys; without the bucket, registrations that store files answer 503. The endpoint is operator configuration and is never taken from a request. |
| `GEO_SCRATCH_DIR` | `$TMPDIR/geo-server` | Work folder for fetched and uploaded boundary files. Each request gets its own folder, removed afterwards. |
| `GEO_BOUNDARY_MAX_BYTES` | `268435456` (256 MiB) | Largest boundary file accepted, by URL or upload. Larger files answer 413. |
| `GEO_INGEST_TIMEOUT` | `600` | Seconds allowed for one boundary fetch, GDAL run or upload. |
| `GEO_RASTER_URL` | unset | Base URL of the TiTiler sidecar used by the tile proxy, for example `http://localhost:8081`. Only geo-server calls it; clients never see it. `/health` reports `raster: up` or `down` when it is set. |
| `GEO_PUBLIC_URL` | unset | The public base URL clients use, for example `https://geo.example.com`. Used in TileJSON `tiles`. Optional at startup; while it is unset, vector TileJSON uses the request `Host` header and raster TileJSON answers 503 naming this setting. Tiles still work. |
| `GEO_QUERY_MAX_ROWS` | `5000` | |
| `GEO_QUERY_TIMEOUT_MS` | `10000` | |
| `GEO_PROJECTION_TTL_DAYS` | `7` | Default time to live of a registered projection. |
| `GEO_PROJECTION_TTL_MAX_DAYS` | `365` | Longest `ttl_days` a request may ask for. |
| `GEO_PROJECTION_MAX_BYTES` | `67108864` | Largest projection file, and largest geometry_ref file read for its join key. |
| `GEO_PROJECTION_MAX_ROWS` | `1000000` | Most rows in a projection file. |
| `GEO_LOCAL_DATA_DIR` | unset | Absolute directory for local geometry_ref files. Unset means no local geometry reads. |
| `GEO_ALLOWED_SOURCE_PREFIXES` | empty | Comma-separated prefixes, each `s3://bucket/path/`, `https://host/path/`, `http://host/path/` or an absolute local directory (`/srv/tiles/`, read only by PMTiles tile sources). Userinfo, query, fragment, dot segments, backslashes and whitespace are refused at startup. Boundary registration may read an `http://` prefix; dataset registration by URL accepts only `s3://` and `https://` URLs. An `s3://` prefix may name any bucket (for example a host's own) and needs `GEO_S3_BUCKET` and the keys, which are used to read it. |
| `GEO_ASYNC_THRESHOLD_BYTES` | `52428800` (50 MB) | Uploads above this are converted as a background job. Must not exceed `GEO_MAX_UPLOAD_BYTES`. |
| `GEO_MAX_UPLOAD_BYTES` | `524288000` (500 MB) | Largest upload, and largest source read for registration by URL. |
| `GEO_GDAL_TIMEOUT_SECS` | `300` | Each GDAL process is stopped at this limit. |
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

Codes: `unauthorized`, `forbidden`, `not_found`, `method_not_allowed`, `bad_request`, `unavailable`, `upstream_error`, `internal`.

`upstream_error` (502) means the tile service answered with an error or a redirect. Its body is never passed on. `unavailable` (503) on a tile route means the service is not reachable.

## Registering datasets

`POST /v1/datasets` registers a dataset. Two forms:

- **Upload** (`multipart/form-data`): a `file` part, plus optional `kind`, `metadata` (a JSON object),
  `ttl_days` and `pinned`. Shapefile zip, GeoJSON, GeoPackage and CSV (a `lat`/`lon` pair or a `wkt`
  column) are converted with GDAL to GeoParquet in EPSG:4326, with PMTiles for drawing. A plain GeoTIFF
  becomes a COG. GeoParquet, PMTiles and COG files are validated and stored as they are. Stored files
  live under `datasets/<id>/` in `GEO_S3_BUCKET`.
- **URL** (`application/json`): `{"url", "kind", "metadata"?, "ttl_days"?, "pinned"?}`. Only
  `s3://` and `https://` URLs under `GEO_ALLOWED_SOURCE_PREFIXES` are accepted, and only GeoParquet,
  PMTiles and COG files. The file is read once to validate it and is not copied. Redirects are refused.
  `s3://` objects are read from the bucket in the URL with the server's S3 keys, so those keys need
  read access to every allowlisted bucket.

Responses: `201 {id, kind, brief}`. An upload larger than `GEO_ASYNC_THRESHOLD_BYTES` (50 MB by
default) returns `202 {job_id, status}`; poll `GET /v1/jobs/{job_id}` (only the host that started it
can read it). A failed job or conversion carries GDAL's message in `error.detail`.

`projection` and `boundary` are refused with `422 unsupported_kind`. Other errors: `422` with
`kind_mismatch`, `format_mismatch`, `source_not_allowed`, `redirect_refused`, `source_unreadable` or
`conversion_failed`; `413 payload_too_large` above `GEO_MAX_UPLOAD_BYTES` (500 MB by default).

Jobs run in this process; a job still running at a restart is marked
failed (`interrupted`), and the host can upload the file again.

## API description

`GET /openapi.json` is the OpenAPI document; `GET /docs` is a small page that lists the routes
without loading anything from the network.

## Raster tiles

`GET /v1/tiles/{id}/{z}/{x}/{y}` returns a PNG tile of a raster dataset. `GET /v1/tiles/{id}.json` returns its TileJSON, whose `tiles` points back at geo-server. Both need a bearer token and check dataset access on every request (404 for an unknown dataset, 403 for one the host may not read).

The client may send only `colormap` (`blues`, `viridis`, `rdbu` or `openui`), `rescale` (`min,max`) and `expression` (band references such as `b1`, numbers, `+ - * /` and parentheses, at most 200 characters). Any other key, including `url`, and any repeated key gets 400. The dataset's location is read from the registry and is never accepted from a client.

The same routes serve vector tiles for every other dataset kind (see `docs/tiles.md`); the handler picks the raster path when the dataset's kind is `raster`. `/v1/tiles/{id}` reads `.json` from its segment, because axum does not allow a parameter followed by a literal in one segment; a segment without `.json` is 404.
