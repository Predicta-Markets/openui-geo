# Vector tiles

geo-server serves vector tiles for registered datasets under `/v1/tiles/`. Tiles are read through martin-core's PMTiles source; PostGIS tables are tiled with fixed server-built SQL.

## Routes

| Route | Answer |
| --- | --- |
| `GET /v1/tiles/{id}.json` | TileJSON 3.0: `bounds`, `minzoom`, `maxzoom`, `vector_layers` and signed `tiles` URLs. |
| `GET /v1/tiles/{id}/{z}/{x}/{y}` | One gzip Mapbox vector tile. `204` when the tile is empty, `304` when `If-None-Match` matches. |

Tile responses carry `Content-Type: application/vnd.mapbox-vector-tile`, `Content-Encoding: gzip`, `ETag` and `Cache-Control: private, max-age=3600`. An unknown dataset is `404`, a dataset the host may not read is `403`. A dataset with no vector tiles (for example DuckDB) is `404`. Raster datasets share these routes and are proxied to the TiTiler sidecar instead (see `server/README.md`, Raster tiles).

## Sources

- `source=pmtiles`: `location` is a local path, `s3://bucket/key` or `http(s)://` URL, and must start with one of `GEO_ALLOWED_SOURCE_PREFIXES` (the configured S3 bucket is always allowed). `..` is refused. GeoParquet datasets are served through the PMTiles made at registration; tiling GeoParquet directly with DuckDB waits for geo-query.
- `source=postgis`: `location` is `schema.table`. Each part is a plain identifier; system schemas are refused. The table needs a registered geometry column, `geom` by default or `geometry_ref: {"column": "name"}`. Number, boolean and text columns become tile properties. Other location formats (functions, live sources) come with the live sources card.

## Auth and signed URLs

Send the token as `Authorization: Bearer`. MapLibre cannot always set headers, so TileJSON returns tile URLs ending in `?exp=<unix seconds>&host=<host>&sig=<hex>`. The signature is HMAC-SHA256 over the dataset id, expiry and host, so it only works for that dataset. It is accepted only on `/v1/tiles/` paths, only when no `Authorization` header is sent, and the host in it still goes through the dataset permission check on every request. A signed TileJSON request returns its own signature, so a signature cannot be used to mint a longer one. Request logs never include the query string.

## Configuration

| Variable | Meaning |
| --- | --- |
| `GEO_TILE_SIGNING_SECRET` | Required. HMAC key. The server does not start without it. |
| `GEO_TILE_SIG_TTL_SECS` | Signature lifetime, default 3600. |
| `GEO_PUBLIC_URL` | Base URL for tile URLs in TileJSON. Defaults to the request `Host` header. |
