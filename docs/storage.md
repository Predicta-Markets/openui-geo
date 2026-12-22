# Storage

Every file a map draws is a dataset, and geo-server keeps a record of it. The file itself can live in two
places. Keep it in your own storage and register it by URL. That is the recommended way, because the file
stays under your control and geo-server reads it once to check it. Hosts without storage of their own can
upload the file, and geo-server keeps a managed copy in its bucket.

## Recommended: keep the files, register them by URL

Put the generated file in storage you already run, then register its URL:

- **Datasets** (`POST /v1/datasets` with JSON): an `s3://` or `https://` URL. The URL must sit under one of
  the prefixes in `GEO_ALLOWED_SOURCE_PREFIXES`, for example `s3://levdex-files/maps/` or
  `https://files.example.com/maps/`. Only GeoParquet, PMTiles and COG files are accepted. Redirects are refused.
  geo-server reads the file once to validate it and does not copy it.
- **Projections** (`POST /v1/projections`): an `http://` or `https://` URL to a public host, with no username
  or password, no `..` segments and no private or loopback address. geo-server fetches it once, with redirects
  off, and checks it against the [projection contract](projection-contract.md). The file size is limited by
  `GEO_PROJECTION_MAX_BYTES`.

For an `s3://` URL, geo-server reads the object with its own S3 keys (`AWS_ACCESS_KEY_ID` and
`AWS_SECRET_ACCESS_KEY`), so those keys need read access to every bucket you register from. An `s3://`
prefix may name any bucket, for example your own, and it needs `GEO_S3_BUCKET` and both keys to be set.
A signed `https://` URL works too, as long as it stays under an allowed prefix (for datasets) and is a
public `https://` URL (for projections). The exception is a raster (COG) dataset: the tile sidecar reads only
local files and `s3://` objects, so register a raster as an `s3://` URL. An `https://` COG is refused when
it is served.

The dataset points at your file and holds no copy of it, so keep the file for as long as the dataset is
registered.

## Managed upload

A host without storage of its own uploads the file as `multipart/form-data`, with a `file` part and a `kind`:

```sh
curl -s -X POST http://127.0.0.1:8080/v1/datasets \
  -H "Authorization: Bearer <token>" \
  -F kind=vector -F file=@wards.geojson
```

geo-server converts what it can. Shapefile zip, GeoJSON, GeoPackage and CSV (with a `lat`/`lon` pair or a
`wkt` column) become GeoParquet in EPSG:4326, with PMTiles for drawing. A plain GeoTIFF becomes a COG.
GeoParquet, PMTiles and COG files are checked and stored as they are. The files live under `datasets/<id>/`
in `GEO_S3_BUCKET`, so managed storage needs `GEO_S3_ENDPOINT_URL`, `GEO_S3_BUCKET`, `GEO_S3_REGION` and both
AWS keys. Without a bucket, a registration that stores files answers `503`.

Limits:

- `GEO_MAX_UPLOAD_BYTES` (500 MB by default) is the largest upload. Larger files answer `413`.
- An upload above `GEO_ASYNC_THRESHOLD_BYTES` (50 MB by default) is converted as a background job. The response
  is `202` with a `job_id`; poll `GET /v1/jobs/{id}`. Only the host that started the job can read it.
- Jobs run in the server process. A job still running when the server restarts is marked failed, and the host
  can upload the file again.

## Querying a stored file

SQL queries, spatial joins and reaggregation read local files only. For a dataset whose file is at an `s3://`
location, a managed upload or a registered `s3://` URL, geo-server first copies the file into `GEO_QUERY_CACHE_DIR`
and the query reads that copy. A request never names the file: the copy is made only for a dataset the host may
read, and the query engine is allowed that one path.

- A file larger than `GEO_QUERY_CACHE_MAX_FILE_BYTES` (512 MiB by default) is refused with `422`
  `dataset_unsupported_location`, and nothing is kept.
- A copy is used for `GEO_QUERY_CACHE_TTL_SECS` (an hour by default). After that the file is read again, so a
  file you replace at the same URL shows up within the hour.
- The folder holds at most `GEO_QUERY_CACHE_MAX_BYTES` (2 GiB by default); the oldest copies go first.
- A deleted or expired dataset can no longer be queried. Its copy is removed the next time any query makes a
  copy after the TTL has passed.
- An `https://` file cannot be queried yet. Register it as an `s3://` URL, or upload it.

## Time to live

Each dataset expires after a number of days, and an expired dataset is removed:

| Dataset | How long it lasts | Set by |
| --- | --- | --- |
| Uploaded or URL-registered dataset | Its `ttl_days`, if sent | `ttl_days` in the request |
| Projection | `ttl_days`, default `GEO_PROJECTION_TTL_DAYS` (7), at most `GEO_PROJECTION_TTL_MAX_DAYS` (365) | `ttl_days` in the request |
| Result of a query that is written as a dataset | `GEO_QUERY_DERIVED_TTL_DAYS` (7) | the server setting |

`ttl_days` must be a positive whole number. The expiry job runs every `GEO_EXPIRY_INTERVAL_SECS` (300 by
default; `0` turns it off). It removes expired datasets that are not pinned: the registry record always, and
the stored files for managed datasets. A URL-registered dataset has no stored file, so only its record goes;
the file stays where you put it.

## Pinning

A pinned dataset is never removed by the expiry job. Pin one with `POST /v1/datasets/{id}/pin`, or send
`pinned: true` when you register it (both the upload and the URL forms, and the projection request accept
it). Pin what a published answer still draws. A pinned dataset does not expire, so remove it yourself with
`DELETE /v1/datasets/{id}` when the answer is no longer needed.

## Visibility

A dataset belongs to the host whose token registered it. A host sees the datasets it owns or has been
granted, and cannot read another host's dataset. Tokens and host names are set in `GEO_SERVER_TOKEN`; see
[server settings](../server/README.md#settings).

## Settings at a glance

| Variable | What it controls |
| --- | --- |
| `GEO_ALLOWED_SOURCE_PREFIXES` | The URLs a dataset may be registered from |
| `GEO_S3_ENDPOINT_URL`, `GEO_S3_BUCKET`, `GEO_S3_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | Managed storage, and the keys used to read `s3://` URLs |
| `GEO_MAX_UPLOAD_BYTES`, `GEO_ASYNC_THRESHOLD_BYTES` | Upload size, and the size above which an upload becomes a job |
| `GEO_PROJECTION_TTL_DAYS`, `GEO_PROJECTION_TTL_MAX_DAYS`, `GEO_PROJECTION_MAX_BYTES` | Projection lifetime and size |
| `GEO_QUERY_DERIVED_TTL_DAYS`, `GEO_EXPIRY_INTERVAL_SECS` | Query results and the expiry job |
| `GEO_QUERY_CACHE_DIR`, `GEO_QUERY_CACHE_MAX_FILE_BYTES`, `GEO_QUERY_CACHE_MAX_BYTES`, `GEO_QUERY_CACHE_TTL_SECS` | Where files at `s3://` locations are copied for queries, and how large and how long the copies are kept |

The full list with defaults is in [`server/README.md`](../server/README.md#settings).
