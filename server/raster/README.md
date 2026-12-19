# geo-raster

TiTiler sidecar for geo-server: COG tiles, TileJSON and zonal statistics. Internal only. geo-server is the one caller;
clients never reach this process. Hosts and clients use `GET /v1/tiles/...` on geo-server.

## Versions

Locked in `uv.lock`, Python 3.14 only:

| Package | Version | Licence |
| --- | --- | --- |
| titiler-core | 2.5.0 | MIT |
| rio-tiler | 9.6.1 | BSD-3-Clause |
| rasterio | 1.5.2 | BSD-3-Clause |
| fastapi | 0.168.1 | MIT |
| uvicorn | 0.58.0 | BSD-3-Clause |

Routes used from TiTiler (checked against the locked version):

- COG tile: `GET /cog/tiles/WebMercatorQuad/{z}/{x}/{y}`
- TileJSON: `GET /cog/WebMercatorQuad/tilejson.json`

## Routes

| Path | Notes |
| --- | --- |
| `/cog/tiles/WebMercatorQuad/{z}/{x}/{y}` | PNG tile. `url` is required; `colormap_name`, `rescale` and `expression` are passed to TiTiler. |
| `/cog/WebMercatorQuad/tilejson.json` | TileJSON for the same query. |
| `/healthz` | Liveness, `{"status": "ok"}`. |
| `POST /stats` | Zonal statistics. JSON body, GeoParquet response. See [Zonal statistics](#zonal-statistics). |

### Zonal statistics

`POST /stats` takes `{"raster": <source>, "zones": <source>, "zone_field": <column>, "stats": [...], "band": 1}`.
`raster` and `zones` are sources checked as above (an allowed local path or an allowed `s3://` URL).
`zones` is a GeoParquet of polygons. The response is a GeoParquet with the zone code column, one
column per statistic (`count` is an integer, the others are floats; a zone with no valid cells has
nulls), and the zone geometry copied from the zones file as WKB. Its summary is returned in the
`X-Geo-Raster-Summary` header as JSON: `zone_count`, `code_field` and `columns`.

- Statistics: `mean`, `min`, `max`, `sum`, `count`, `p10` and `p90` (numpy percentiles, linear).
  Nodata and non-finite cells are left out. A pixel belongs to a zone when its centre is inside it.
- Both sources must be EPSG:4326. A GeoParquet with no CRS is read as WGS 84 (GeoParquet's default).
  A different CRS gets 400; nothing is reprojected.
- Limits, from the environment: `GEO_RASTER_STATS_MAX_ZONES` (5000) and `GEO_RASTER_STATS_MAX_PIXELS`
  (50000000). The pixel total comes from the raster's size, checked before any read; over a limit is
  413. Zones are read through their metadata, so an oversized zones file is refused before its rows
  are read.
- `GEO_RASTER_STATS_TIMEOUT_SECS` (60) is checked between zones. The run stops with 504 `timeout`.
- Errors use FastAPI's `{"detail": ...}` shape with a fixed message per case.
- The time limit is checked between zones only, so one very large zone can run past it. The cell
  limit caps how far: at most `GEO_RASTER_STATS_MAX_PIXELS` cells are read for one zone.
- An `s3://` zones source reads through pyarrow, not rasterio. It uses the repository's shared S3
  settings, `GEO_S3_ENDPOINT_URL` and `GEO_S3_REGION` (as `.env.example`, `docker-compose.yml` and
  the workspace set them), with `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`.
  `GEO_RASTER_S3_ENDPOINT` overrides the endpoint for the sidecar only. Without an endpoint and keys
  an `s3://` zones source is a 400 (not a crash).
- A boundary's zone file is stored at `s3://<bucket>/boundaries/<id>-<hex>.zones.parquet`, so
  statistics over boundaries need `s3://<bucket>/boundaries/` (or `s3://<bucket>/`) in
  `GEO_RASTER_ALLOWED_PREFIXES`. geo-server reports a sidecar that cannot read the zones as 502, not
  as the caller's mistake.

Every request is checked before TiTiler reads anything:

- `url` must be an absolute local path under an allowed prefix, after symlinks and `..` are resolved,
  or an `s3://` URL under an allowed `s3://` prefix. Anything else gets 400.
- `expression` may contain only `b<digits>`, numbers, `+ - * /`, parentheses and spaces, at most
  200 characters, and it may be given once. Doubled operators (`**`, `//`) are refused. Anything
  else gets 400.

## Settings

| Variable | Default | Notes |
| --- | --- | --- |
| `GEO_RASTER_HOST` | `127.0.0.1` | Bind address. Only an explicit value changes it. Do not set `0.0.0.0` in the image. |
| `GEO_RASTER_PORT` | `8081` | Port. Matches `GEO_RASTER_URL` in `.arya/compose.yml`. |
| `GEO_RASTER_ALLOWED_PREFIXES` | empty (no sources) | Comma-separated local directories and optional `s3://` prefixes. Empty means every source gets 400. |
| `GEO_S3_ENDPOINT_URL` | unset | Shared S3 endpoint (RustFS in the workspace, `http://rustfs:9000`). pyarrow reads `s3://` zones through it. |
| `GEO_S3_REGION` | `us-east-1` | Shared S3 region for `s3://` zones. Falls back to `AWS_REGION`, then `AWS_DEFAULT_REGION`. |
| `GEO_RASTER_S3_ENDPOINT` | unset | Overrides `GEO_S3_ENDPOINT_URL` for the sidecar only. With neither set, `s3://` zones are refused. |
| `GEO_RASTER_STATS_MAX_ZONES` | `5000` | Most zones one statistics run may cover. |
| `GEO_RASTER_STATS_MAX_PIXELS` | `50000000` | Most raster cells one statistics run may cover. |
| `GEO_RASTER_STATS_TIMEOUT_SECS` | `60` | Seconds one statistics run may take, checked between zones. |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` (and the usual region variable) | unset | Needed in the sidecar's environment only when an `s3://` prefix is allowed. Read by rasterio's S3 access and by pyarrow for `s3://` zones. The Python tests use local paths; `raster_stats_e2e` (geo-server, run by hand) reads a boundary's zones from RustFS. |

Start it with `uv run python -m geo_raster` (or the `geo-raster` script). It binds 127.0.0.1, so it is
not reachable from outside its own container or host.

## Checks

From the repository root, through `ws` in Arya runs:

```sh
ws sh .arya/checks.sh python
```

That runs ruff, `mypy src` (strict, no overrides needed) and pytest on `testdata/rainfall_sample.tif`.

## Deployment notes

- The image card (OUG-35) owns the Dockerfile. Its `CMD` must call `python -m geo_raster`. A `CMD`
  that binds `0.0.0.0` would expose the sidecar.
- The `raster` service in `docker-compose.yml` runs this as a separate container with port 8081
  published to the host and `GEO_RASTER_URL=http://raster:8081` on geo-server. That contradicts the
  127.0.0.1, same-image design. It is not changed by OUG-18; it has to be folded into the geo-server
  image or dropped in OUG-35. Listed under Follow-ups in the PR.
