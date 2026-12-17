// Identifier patterns shared by the OpenUI schemas. Prefixes follow server/migrations/0002_datasets.sql:
// `ds_` for vector, points, raster and table; `proj_` for projection; `bnd_` for boundary.

/** A dataset ID. The only dataset ID pattern in `src/openui`. */
export const DATASET_ID = /^(ds|proj|bnd)_[A-Za-z0-9_-]{1,64}$/;
