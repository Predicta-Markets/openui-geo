// Identifier patterns shared by the OpenUI schemas. Prefixes follow server/migrations/0002_datasets.sql:
// `ds_` for vector, points, raster and table; `proj_` for projection; `bnd_` for boundary.

/** A dataset ID. The only dataset ID pattern in `src/openui`. */
export const DATASET_ID = /^(ds|proj|bnd)_[A-Za-z0-9_-]{1,64}$/;

/** A boundary ID: `bnd_` then lowercase letters, digits and underscores (at most 100 characters), as the catalog registers it. */
export const BOUNDARY_ID = /^bnd_[a-z0-9_]{1,96}$/;
