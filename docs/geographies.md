# Geographies

A map of administrative areas (wards, districts, ZCTAs, tracts, H3 cells) is a boundary. Boundaries live in
geo-server's catalogue, and datasets join to them by code. A name never identifies an area: "Westlands" is a
label for a code such as `KE047A`, and a name in a host's data has to be matched to that code before it can
be drawn.

## Boundaries and the catalogue

Register a boundary once for each country and level, and every host that can read it uses the same record.
Register it with `POST /v1/boundaries`. The body is JSON, with `url` pointing at the file (an `http://`,
`https://` or `s3://` URL), or `multipart/form-data` with the file in a `file` part and the metadata as text parts.
Send the file or the URL, not both.

The file is GeoJSON, GeoParquet, GeoPackage (`.gpkg`), FlatGeobuf (`.fgb`), a zipped Shapefile (`.zip`) or
KML (`.kml`), named with its extension. The features are polygons or multipolygons. A file in a projected CRS, such
as UTM, is moved to EPSG:4326 on the way in, and its original CRS is kept as `crs_source`.

| Field | Required | Meaning |
| --- | --- | --- |
| `id` | yes | `bnd_<name>_<vintage>`, for example `bnd_ke_adm3_2022`. Ids are unique; a second registration gets `409`. |
| `name` | no | Display name. Defaults to the id. |
| `level` | yes | `adm0` to `adm5`, `zcta`, `tract`, `h3:<resolution>` or `custom`. |
| `vintage` | yes | The version of the boundary, the suffix of the id. |
| `code_field` | yes | The column of the file that holds the code. |
| `code_system` | yes | `pcode`, `geoid`, `h3` or `custom`. |
| `name_field` | no | The column with the display name, for labels and for matching names. |
| `unit_label` | no | A singular noun for one unit, such as `ward`. Briefs say `units` when unset. |
| `parent`, `parent_code_field` | no | The parent boundary's id, and the column of this file that holds the parent's code. The second is required with the first. |
| `source` | yes | Who published the data, for attribution. |
| `licence` | yes | The licence the data is published under. |
| `min_zoom`, `max_zoom` | no | The zoom range the boundary is drawn at. Defaults are 0 to 12 (the maximum is 22). |

Each boundary carries its licence and source. **GADM data is refused**: its licence does not allow commercial use, so do not register GADM files, and geo-server does not
bundle any. Use official sources, such as national statistics offices or the US Census Bureau.

A registration that cannot be read answers `400`, a file over `GEO_BOUNDARY_MAX_BYTES` answers `413`, and a
storage or GDAL outage answers `503`. Use `GET /v1/boundaries` to list the boundaries a host can see, and
`GET /v1/boundaries/{id}/codes?q=<text>&limit=<n>` to search their codes (a case-insensitive match on a code
or a name, at most 50 results).

## Codes, not names

Joins use codes. The codes come from the boundary, and no model and no host guesses them. Two routes turn a
host's data into codes:

- **Matching a name column.** `POST /v1/geographies/match` takes a dataset, the column that holds the names
  (or the boundary's own codes, which match exactly),
  the target boundary and, optionally, a `parent_scope` (only names under one parent code, such as one
  district). It returns a join with a code suggestion and a confidence for each row, and the rows it could not
  match. Rows are never dropped silently. A person resolves them with `PATCH /v1/geographies/match/{join_id}`:
  accept a suggestion, pick a code, or leave the row out. The source data is not changed. Read the join with
  `GET /v1/geographies/match/{join_id}`, and query the resolved rows with `/v1/query` as a `FROM ds_...` table.
- **Assigning points to areas.** `POST /v1/geographies/spatial-join` takes a points dataset (a file in EPSG:4326)
  and a target boundary, and counts the points in each area, with optional aggregates. The result is a table
  dataset keyed by the boundary's code, and it expires after `GEO_QUERY_DERIVED_TTL_DAYS` (7 days by default).
  The table can be passed straight to `VectorLayer` as its `dataset`, with the count column as `colorBy`: the
  areas of the boundary are drawn and coloured by the counts, with no tiles of the table itself.

- **Keying a table that already has codes.** When a file dataset has a column of the boundary's own codes, ask
  `POST /v1/query` to write the result with `materialize: true` and
  `geometry_ref: {"boundary": "bnd_ke_adm1_2013", "join_key": "code"}`. `join_key` is the boundary's code field and
  must be a column of the result. Every value of it has to be a code of the boundary: if not, the answer is `422`
  `unknown_boundary_codes` with the first unmatched values, and nothing is written. The result is a table dataset
  keyed to the boundary, like a spatial join's, so it goes to `VectorLayer` as its `dataset`, with a value column as
  `colorBy`. It expires after `GEO_QUERY_DERIVED_TTL_DAYS`.

A model reaches the same routes through the tools in [LLM surface](llm-surface.md#tools). Its `spatial_join` tool
is the same join as `POST /v1/geographies/spatial-join`.

## ZIP codes and ZCTAs

A ZIP code is a USPS delivery route, not a polygon, and ZIP codes change as routes change. A ZCTA (ZIP Code
Tabulation Area) is the Census Bureau's polygon for each ZIP code, so it can be drawn and joined. Register ZCTAs
as a boundary with `level` `zcta`, and key the data by ZCTA code.

If your data is keyed by ZIP code, convert it to ZCTAs before it can be mapped. geo-server does not ship a
ZIP-to-ZCTA table and never guesses one. Register your own as a crosswalk (see below), then move the data with
`POST /v1/geographies/reaggregate`.

## Moving data to another geography

Some data is keyed by a unit that does not match the boundary you want to draw: old district boundaries, ZIP
codes, or ZCTAs where the data is by county. Two routes move it. Both make a new dataset keyed to the target
boundary, and it expires after `GEO_QUERY_DERIVED_TTL_DAYS`.

- **Rolling up.** `POST /v1/boundaries/{id}/rollup` sums count columns from a finer boundary to its parent, using
  the parent links of the catalogue. The sums are exact, and the result is labelled "Rolled up". Rates are not
  rolled up.
- **Reaggregating through a crosswalk.** A crosswalk is a weighted table between two boundaries.
  `POST /v1/crosswalks` registers one. With `weights` `area`, the server computes it from the two boundaries'
  geometry. With `population` or `custom`, you send a file of `from_code,to_code,weight` rows, where `weight` is
  the share of the source code that lands in the target. A source whose shares add up to more than 1 is refused,
  and the server never rescales your file. `POST /v1/geographies/reaggregate` then moves a dataset through it:
  `method` `sum` for counts, `mean` for rates (area crosswalks only).

A reaggregated dataset is an estimate, and it says so: it is flagged `estimated`, and its label reads
`Estimated (area-weighted)`, `Estimated (population-weighted)` or `Estimated (custom weights)`. The response
reports `unmatched` source rows and the `uncovered` part of each column. Area crosswalks are approximate: their
areas come from boundary tiles at the zoom recorded on the crosswalk, so small units are rougher than large ones.
Say on the map that the values were moved.

## Limits

- Boundary files are at most `GEO_BOUNDARY_MAX_BYTES` (256 MiB by default).
- A boundary fetch, GDAL run or upload is stopped after `GEO_INGEST_TIMEOUT` seconds (600 by default).
- A match with more distinct values than the row limit answers `413`.

The settings are in [`server/README.md`](../server/README.md#settings). The routes and their responses are in the
[API reference](api.md).
