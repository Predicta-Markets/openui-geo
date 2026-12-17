# geo-raster

TiTiler sidecar for geo-server: COG tiles and TileJSON. Internal only. geo-server is the one caller;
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
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` (and the usual region variable) | unset | Needed in the sidecar's environment only when an `s3://` prefix is allowed. Read by rasterio's S3 access. Not tested here: the tests use local paths only. |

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
