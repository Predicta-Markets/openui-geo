# Projection contract

Hosts compute projections in their own code. geo-server never runs a projection method: it
checks the file a host produced against this contract, then registers it as a `proj_` dataset
so every projection component can read it (see [decisions](decisions.md)).

Register a file with `POST /v1/projections`. The machine-readable form of this contract is
[`projection-contract.schema.json`](projection-contract.schema.json), and
[`projection-contract.example.csv`](projection-contract.example.csv) is a valid file.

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

## Fixtures

`testdata/projection_sample.parquet` follows this contract. Its periods are strings (`"2019"` to
`"2030"`), which the Parquet rule accepts. Its observed rows (2019 to 2024) have no interval, and
its projected rows (2025 to 2030) have one for `baseline`, `low` and `high`.
