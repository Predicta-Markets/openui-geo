# geo-server

One base URL for datasets, queries, tiles and briefs. This is the skeleton: config, token auth,
the error shape, health, version and OpenAPI. Data endpoints come in later cards.

## Run

The one-image way to run geo-server (with the raster sidecar) is the Docker image below. The rest of
this section runs geo-server from source.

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

### Backfilling boundary geometry

Boundaries registered before spatial joins existed have no GeoParquet copy of their polygons, so a join
refuses them. `backfill-boundary-geometry` builds the copy from each boundary's zones file and records it:

```sh
ws cargo run --manifest-path server/Cargo.toml -- backfill-boundary-geometry
```

- Run it where `serve` runs, with the same config. The copy is a local file that `serve` reads, so
  `GEO_BOUNDARY_GEOMETRY_DIR` must be the same absolute path `serve` uses. A relative path is refused
  before any boundary is read, as is a run without managed storage (the S3 settings).
- The first output line is `geometry directory: <path>`. Then one line per boundary (`filled`, `already had
  a copy`, `no zones file; register it again to join it`, `deleted while the copy was built` or `failed: <reason>`)
  and a summary line.
- Exit codes: `0` when no boundary failed (boundaries without a zones file are reported, not failures);
  `1` when a pre-flight check fails or any boundary fails; `2` when the configuration is invalid.
- It is safe to run again: boundaries that have a copy are skipped.
- A boundary with no zones file (registered before zone statistics) is not backfilled, and stays on the
  `boundary_no_geometry` answer until it is registered again.

## Settings

Missing or invalid values stop the process with one message that lists every problem.

| Variable | Default | Notes |
| --- | --- | --- |
| `GEO_SERVER_BIND` | required | For example `0.0.0.0:8080`. |
| `GEO_SERVER_TOKEN` | required | Comma-separated tokens, see below. |
| `GEO_DATABASE_URL` | required | Postgres with PostGIS. |
| `GEO_TILE_SIGNING_SECRET` | required | Key that signs tile URLs. Keep it secret; it is never printed. Signed tile URLs stay valid for `GEO_TILE_SIG_TTL_SECS` (3600 by default). |
| `GEO_DUCKDB_EXTENSION_DIR` | required for `serve` | Folder with the DuckDB spatial extension. The Docker image sets it. `serve` refuses to start without it. |
| `GEO_EXPIRY_INTERVAL_SECS` | `300` | How often the expiry job removes expired, unpinned datasets. `0` turns it off. |
| `GEO_QUERY_DERIVED_TTL_DAYS` | `7` | Time to live of a query result written as a dataset (a materialized result or a spatial join). |
| `GEO_QUERY_DERIVED_DIR` | `./data/derived` | Folder for query results written as datasets (materialized results and spatial joins). The image sets `/var/lib/geo-server/derived`. Mount a volume there: a restart otherwise loses the files while their registry rows remain. |
| `GEO_QUERY_CACHE_DIR` | `./data/query-cache` | Folder where files stored at `s3://` locations (managed uploads and registered URLs) are copied so a query, join or reaggregation can read them. The image sets `/var/lib/geo-server/query-cache`. It holds only copies, so it needs no volume. |
| `GEO_QUERY_CACHE_MAX_FILE_BYTES`, `GEO_QUERY_CACHE_MAX_BYTES` | 512 MiB, 2 GiB | The largest file copied, and the most the folder holds (the oldest copies go first). A larger file answers `422 dataset_unsupported_location`. |
| `GEO_QUERY_CACHE_TTL_SECS` | `3600` | Seconds a copy is used before the file is read again, so a file replaced at the same URL is picked up. |
| `GEO_BOUNDARY_GEOMETRY_DIR` | `./data/boundary-geometry` | Folder for the GeoParquet copy of each registered boundary, which spatial joins read. The image sets `/var/lib/geo-server/boundary-geometry`. Mount a volume there, or joins and re-registration are lost on restart. A local copy ties joins to the instance that registered the boundary; S3 is a later step. Boundaries registered before the copy existed have none: run `backfill-boundary-geometry` (see above) with the same absolute path as `serve`. |
| `GEO_S3_ENDPOINT_URL`, `GEO_S3_BUCKET`, `GEO_S3_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | unset | Managed storage in `GEO_S3_BUCKET`: dataset files under `datasets/`, boundary tiles under `boundaries/`. Setting the bucket requires both keys; without the bucket, registrations that store files answer 503. The endpoint is operator configuration and is never taken from a request. |
| `GEO_SCRATCH_DIR` | `$TMPDIR/geo-server` | Work folder for fetched and uploaded boundary files. Each request gets its own folder, removed afterwards. |
| `GEO_BOUNDARY_MAX_BYTES` | `268435456` (256 MiB) | Largest boundary file accepted, by URL or upload. Larger files answer 413. |
| `GEO_INGEST_TIMEOUT` | `600` | Seconds allowed for one boundary fetch, GDAL run or upload. |
| `GEO_RASTER_URL` | unset (the image sets `http://127.0.0.1:8081`) | Base URL of the TiTiler sidecar used by the tile proxy. Only geo-server calls it; clients never see it. `/health` reports `raster: up` or `down` when it is set. |
| `GEO_RASTER_STATS_MAX_ZONES` | `5000` | Most zones one `POST /v1/raster/{id}/stats` run may cover; more is 413. |
| `GEO_RASTER_STATS_TIMEOUT_SECS` | `60` | Seconds one statistics run may take. The sidecar stops at this limit; geo-server waits 10 s longer. Over it is 504 `timeout`. |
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
| `GEO_PG_CONNECTIONS` | empty | Named PostGIS connections for live sources, as `{"name": {"url", "max_age"?, "hosts"?}}`. Each URL logs in as a read-only role. `hosts` lists the token hosts that may register datasets on the connection. Unset `hosts` means any host, and when more than one token host is configured, startup logs a warning for each such connection. Every host in `hosts` must have a token in `GEO_SERVER_TOKEN`. A host outside the list gets the same 400 as an unknown connection. Tiles, TileJSON and queries check the dataset's owner against `hosts` again, so removing a host also stops its datasets (503). |

Logs are JSON on stdout (`RUST_LOG` sets the level). They carry method, path without the query
string, request id, host, status and latency. Never tokens, headers, bodies or query results.

## Docker image

Releases publish the image as `ghcr.io/predicta-markets/geo-server:0.4.4` (public, no login). To use it, replace `geo-server` with that name
in the `docker run` below and skip the build.

`server/Dockerfile` is one image for a host: geo-server (release build, `--locked`), the TiTiler raster
sidecar, GDAL and tini. Build it from the repository root, because the build reads `server/` and `testdata/`:

```sh
docker build -f server/Dockerfile -t geo-server .
docker run --rm -p 127.0.0.1:8080:8080 \
  -v geo-server-data:/var/lib/geo-server \
  -e GEO_SERVER_TOKEN=levdex=<token> \
  -e GEO_DATABASE_URL=postgres://<user>:<password>@<host>:5432/<db> \
  -e GEO_TILE_SIGNING_SECRET=<random-secret> \
  -e GEO_PUBLIC_URL=https://geo.example.com \
  geo-server
```

- **One port.** Only 8080 is exposed. The sidecar listens on 127.0.0.1 inside the container, and the
  entrypoint forces that. `GEO_RASTER_HOST` and `GEO_RASTER_PORT` cannot widen it.
- **Start order.** The entrypoint (`server/docker/entrypoint.sh`, under tini as PID 1) starts the sidecar,
  waits for `/healthz`, runs `geo-server migrate`, then runs `geo-server serve`. It keeps both processes
  and stops both on TERM. If either exits, the container exits non-zero.
- **Migrations need a role that may create the PostGIS extension** (see above). The smoke test uses the
  PostGIS superuser.
- **Non-root.** The image runs as `geo`, uid 10001. The only writable paths are `/var/lib/geo-server`
  (the working directory, the scratch folder, `GEO_QUERY_DERIVED_DIR` at `/var/lib/geo-server/derived`
  and `GEO_BOUNDARY_GEOMETRY_DIR` at `/var/lib/geo-server/boundary-geometry`). Mount a named volume over
  `/var/lib/geo-server`, as in the example above, so the boundary copies and derived results outlive the
  container. A named volume copies the image's uid 10001 ownership; a bind mount is root-owned, so
  `chown 10001` the host folder first. Platforms that mount a root-owned volume and cannot chown it
  (Railway) can start the container as root (on Railway, `RAILWAY_RUN_UID=0`): the entrypoint then
  creates the data folders, hands `/var/lib/geo-server` to `geo` and runs everything as `geo`. Keep the Postgres data and these volumes together: registry rows
  that point at a missing copy are broken until the boundary is registered again.
- **No secrets in the image.** The token, the database URL and any S3 keys come at run time (`-e` or
  `--env-file`). The build context excludes `.env*` and `.git` (`server/Dockerfile.dockerignore`).
- **Base image.** `ghcr.io/osgeo/gdal:ubuntu-full-3.13.3`, pinned by its index digest. It has Python 3.14
  and the GDAL Parquet and COG drivers, which the build checks (a build that lacks them fails). Debian's
  GDAL has no Parquet driver, so it is not used. The tag has linux/amd64 and linux/arm64 manifests (checked
  with `docker buildx imagetools inspect`).
- **DuckDB library.** geo-server links DuckDB's prebuilt `libduckdb.so` v2.0.1 (the version the `duckdb`
  crate wraps; same checksums as `.arya/Dockerfile`), installed at `/opt/geo-server/lib` and found through
  the binary's runpath. The base image has its own, older `libduckdb.so` for GDAL in the system library
  path; the build fails if geo-server would load that one.
- **DuckDB spatial extension.** Baked in at `/opt/duckdb/extensions` with the same pin as `.arya/Dockerfile`
  (duckdb 2.0.1). `serve` refuses to start without it, so `/health` answering 200 means `serve` started.
- **Smoke test.** `bash server/docker/smoke.sh <image>` starts PostGIS and the image on a private network,
  registers the sample raster and a GeoParquet sample and checks `/health`, `/docs`, the TileJSON and a PNG
tile, a `/v1/query` over the GeoParquet (DuckDB with the spatial extension), the non-root user,
  that 8081 is unreachable from a second container (8080 answers), that killing the sidecar stops the
  container, and that `docker stop` exits without SIGKILL. `POSTGIS_IMAGE` picks the PostGIS image (default
  `postgis/postgis:17-3.5`). That tag is amd64 only, so on arm64 set it to a multi-arch build of the same
  versions; the CI arm64 leg uses `imresamu/postgis:17-3.5` (linux/amd64 and linux/arm64/v8).
- **Supervisor test.** `bash server/docker/entrypoint_test.sh` runs the six supervisor scenarios with stub
  binaries. It needs no Docker or database.
- **Sample data.** The image bakes in `testdata/rainfall_sample.tif` under `/opt/geo/fixtures/`, and the
  default `GEO_RASTER_ALLOWED_PREFIXES` is that folder. It is sample data, but hosts set their own prefixes.
- **Not in this image yet.** Vector tiles (there is no tiles crate yet), and a route that registers a raster
  dataset (the smoke test inserts the row directly). Both are follow-ups.

## Image size, licences and scans

The CI `docker` job (`.github/workflows/ci.yml`) runs on a GitHub-hosted runner like the other jobs
(x64 for amd64, the GitHub-hosted arm runner for arm64). Both architectures build natively on every
pull request and push. Pull requests read the BuildKit cache and only main writes it. For each
architecture it:

- **Size budget.** Fails when the image is over `server/docker/size-budget-bytes` (4,500,000,000 bytes).
  The number comes from a build with the Rust stage stubbed (3,905,084,360 bytes); the real geo-server
  binary adds to that. The first CI run's measured size is the number to compare
  against, and the budget is reset then if it is far off.
- **Smoke test.** `bash server/docker/smoke.sh <image>`, described above.
- **Licence gate.** `bash server/docker/licence-check.sh <image> <out>` fails on a Rust crate or a sidecar
  Python package whose licence is not MIT, BSD, Apache-2.0 or ISC, unless the licence is in
  `server/docker/licence-exceptions.txt` with a reason. OS packages from the base image are listed in the
  report and not gated. Each exception applies to every package whose licence it satisfies.
- **SBOM.** An SPDX JSON SBOM from syft (`anchore/sbom-action`).
- **Trivy.** `--severity CRITICAL --ignore-unfixed --exit-code 1`. `server/docker/.trivyignore` holds one
  entry per CVE, each with a reason and a review date. A CRITICAL that has a fix is cleared by bumping the
  base digest, never by an entry. Ignored criticals are listed in the pull request.
- **Artifacts.** The SBOM, the licence report and the Trivy report are uploaded as `image-reports-<arch>`.

**Architectures.** The base's index has linux/amd64 and linux/arm64 manifests (checked with
`docker buildx imagetools inspect`), so the arm64 leg is kept. If that manifest is ever removed, the arm64
leg is dropped and a follow-up is added, and the base is not swapped for one that fails the driver check.

**Base and size.** The full OSGeo base is large. A small base was not tried: `ubuntu-full` passes the
driver assertion, and the plan keeps `small` for a failure only.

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
