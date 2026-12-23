# Projection contract

Hosts compute projections in their own code. geo-server never runs a projection method: it
checks the file a host produced against this contract, then registers it as a `proj_` dataset
so every projection component can read it (see [decisions](decisions.md)).

Register a file with `POST /v1/projections`. The machine-readable form of this contract is
[`projection-contract.schema.json`](projection-contract.schema.json), and
[`projection-contract.example.csv`](projection-contract.example.csv) is a valid file.

![A projection file and the map it becomes: five rows for Nairobi on the left, the Kenya county map on the right with dashed outlines, a Projected tag and hatching for the range.](design/examples/projection-contract-example.png)

*Real rows from the Kenya example (2020 observed counts, illustrative growth to 2030), beside the map the change and uncertainty layers draw from them.*

geo-server keeps a Parquet copy of every registered file under managed storage, so `POST /v1/query` can read a `proj_` dataset with `SELECT`, like any other dataset. Registration needs managed storage (the `GEO_S3_*` settings): a server without it answers 503 "managed storage is not configured". The URL the file came from is kept as `source_url` in the provenance.

## Shape

One row per feature, period and scenario. The format is long, so a file can hold any number of
scenarios and periods.

| column | type | rule |
| --- | --- | --- |
| `feature_id` | string | Join key into the `geometry_ref` dataset (ward code, H3 cell, site ID). Required. |
| `period` | date or integer year | An ISO date (`2025-01-01`) or a four-digit year (`2025`). One form per file. Required. |
| `scenario` | string | `baseline`, `low`, `high`, or a named scenario. Required. |
| `value` | number | Point estimate. Required. |
| `low`, `high` | number, optional | Uncertainty interval. Both are empty (no interval) or both are set. |
| `is_projected` | boolean | `false` for observed history, `true` for model output. Required. |
| `method` | string | Method and parameters, for display and audit. Required. |

Extra columns are ignored and not stored. Geometry columns are ignored too, so a GeoParquet file
can be sent as long as the contract columns are present.

The unit of `value`, `low` and `high` is the request's `units` field. It is stored in the
dataset schema and shown in the summary.

## Rules

### Columns

- Every contract column must be present. A missing column is rejected with `missing column: <name>`.
- Column names are matched exactly (case-sensitive).

### Strings

- `feature_id`, `scenario` and `method` are non-empty strings after trimming the whitespace at
  both ends. That is the only normalisation. CSV cells are trimmed before they are read, so a number
  with spaces around it is read as the number.

### Period

- In CSV, a value is either an ISO date (`YYYY-MM-DD`, a real calendar date) or a four-digit
  year (`2025`). Every row must use the same form.
- In Parquet, `period` may be a Date32 or Date64 column, any integer column (read as a year), or
  a Utf8 column whose every value parses under the CSV rules.
- Anything else is the violation `period must be a date or an integer year`.

### is_projected

- Accepts `true`, `false`, `1` or `0`, case-insensitive, in CSV. Parquet must use a Boolean column.
- Any other value is a type error.
- The file needs at least one row with `is_projected` `false` (observed) and at least one with
  `true` (projected).

### Numbers

- `value`, `low` and `high` are decimal numbers without thousands separators (`1234.5`, not
  `1,234.5`).
- `NaN` and infinities are rejected. An empty `value` is an error.
- `low` and `high` are both empty (no interval) or both set. One without the other is an error.
- When `low` and `high` are set, `low <= value <= high`.
- Observed rows normally have no interval. Projected rows may have one.

### Joins

- Every `feature_id` must exist in the `geometry_ref` dataset (the `join_key` column of that
  dataset). The error reports how many rows do not match and the first 20 unmatched IDs.
- When `geometry_ref` is a boundary from the catalog, `join_key` must be the boundary's code
  field, and `feature_id` is checked against the boundary's codes. The boundary cannot be deleted
  while a projection names it.
- A vector or points `geometry_ref` is read from its GeoParquet file under `GEO_LOCAL_DATA_DIR`.

## Limits

- The file size is at most `GEO_PROJECTION_MAX_BYTES` (default 64 MiB). Larger files are rejected
  while they are read.
- The file has at most `GEO_PROJECTION_MAX_ROWS` rows (default 1,000,000).

## Error messages

A rejected file returns `400` with a list of violations in `error.detail.violations`. Each one
is a sentence that names the row or column. Rows are numbered from 1 for the first data row (the
header is not counted). The list holds at most 50 violations. Examples:

- `missing column: low`
- `column value has type string; expected number`
- `row 4: period must be a date or an integer year, got "2025x"`
- `row 4: is_projected must be true, false, 1 or 0, got "maybe"`
- `row 7: low must be <= value`
- `row 9: low and high must both be set or both empty`
- `period mixes dates and years; use one form per file`
- `no observed rows (is_projected = false); a projection needs at least one observed period`
- `no projected rows (is_projected = true); a projection needs at least one projected period`
- `12 rows have a feature_id that is not in the geometry_ref dataset; first 20 unmatched IDs: KE047013, ...`
- `file has 1000001 rows; the limit is 1000000`

## Summary

A successful registration returns `{ "id": "proj_...", "summary": { ... } }`. The summary holds:

- `periods`: the distinct periods, sorted.
- `scenarios`: the distinct scenarios, sorted.
- `row_count`: the number of rows.
- `share_with_intervals`: the share of rows where `low` and `high` are set (0 to 1).
- `columns`: each contract column with its type, and `unit` on `value`, `low` and `high`.

## Provenance

Every request carries a `provenance` object so the projection can be audited later:

- `method`: the method name, for example `synthetic growth`.
- `parameters`: the method parameters, as the host records them. Optional.
- `input_dataset_versions`: the dataset IDs and versions the host used. Optional.
- `run_reference`: the host's conversation or run ID. Optional.

geo-server stores provenance as given and does not interpret it.

## Time to live

A registered projection expires after `ttl_days` days (default `GEO_PROJECTION_TTL_DAYS`, 7).
`ttl_days` must be between 1 and `GEO_PROJECTION_TTL_MAX_DAYS` (default 365). Expired projections
are removed by the expiry job unless they are pinned. `POST /v1/datasets/{id}/pin` keeps a
projection.

## How hosts compute and register projections

geo-server does not run a projection method, so the computing happens in your code. The steps are:

1. **Pick the geometry.** A projection joins to a geometry_ref: a boundary from the catalogue (see
   [geographies](geographies.md)), or a points or vector dataset you have registered. Its `feature_id` values
   must match that geometry's join key.
2. **Compute the values** in your code, one row per feature, period and scenario, with the contract columns.
   Keep observed history (`is_projected` `false`) and model output (`true`) in the same file, and give an
   interval (`low` and `high`) only where you have one.
3. **Write the file** as CSV or Parquet. [`projection-contract.example.csv`](projection-contract.example.csv) is a
   valid file to start from, and `testdata/projection_sample.parquet` is a valid Parquet example.
4. **Publish the file** at a public `https://` URL (or `http://`) that geo-server can reach. See
   [storage](storage.md) for the URL rules.
5. **Register it** with `POST /v1/projections`:

```sh
curl -s -X POST http://127.0.0.1:8080/v1/projections \
  -H "Authorization: Bearer <token>" -H "Content-Type: application/json" \
  -d '{
    "url": "https://files.example.com/projections/wards-2030.csv",
    "geometry_ref": { "dataset_id": "bnd_ke_adm3_2022" },
    "join_key": "pcode",
    "units": "people",
    "ttl_days": 30,
    "pinned": false,
    "provenance": {
      "method": "synthetic growth",
      "parameters": { "rate": 0.03 },
      "input_dataset_versions": { "ds_census_2019": "2019-06" },
      "run_reference": "conversation-123"
    }
  }'
```

The request fields:

| Field | Required | Meaning |
| --- | --- | --- |
| `url` | yes | The published file. An `http://` or `https://` URL on a public host. |
| `geometry_ref.dataset_id` | yes | The dataset the `feature_id` values join to. Must be visible to the host. |
| `join_key` | yes | The column of that dataset. For a boundary, its code field. |
| `units` | yes | The unit of `value`, `low` and `high`, such as `people` or `%`. Shown in the summary. |
| `ttl_days` | no | Days until it expires. Default `GEO_PROJECTION_TTL_DAYS` (7); at most `GEO_PROJECTION_TTL_MAX_DAYS` (365). |
| `pinned` | no | `true` keeps it past its time to live. |
| `provenance` | yes | `method` (required), and optional `parameters`, `input_dataset_versions` and `run_reference`. Stored as given. |

A successful request answers `201` with the projection's ID (`proj_...`) and its summary, which lists the
periods, the scenarios, the row count and which columns carry units. A file that breaks the contract answers
`400` with `error.detail.violations`, as described under [error messages](#error-messages). A geometry the host
cannot read answers `403`, and an unknown one answers `404`.

Two practical notes:

- **Records are for audit.** Provenance is stored as you send it, so record the method and its parameters in
  it. Later you can show which run produced a map.
- **Projected values look projected.** A map layer on a projection draws it with a dashed outline and a
  "Projected" tag, and a `FeatureTable` column marked `projected` gets the same dashed header. Keep the observed
  and projected rows apart in the file (`is_projected`) so the difference shows.

## Fixtures

`testdata/projection_sample.parquet` follows this contract. Its periods are strings (`"2019"` to
`"2030"`), which the Parquet rule accepts. Its observed rows (2019 to 2024) have no interval, and
its projected rows (2025 to 2030) have one for `baseline`, `low` and `high`.
