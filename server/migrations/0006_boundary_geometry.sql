-- Joinable boundary geometry (OUG-30): the local GeoParquet copy of a boundary's polygons, used by
-- spatial joins because DuckDB cannot read the PMTiles the boundary is served from.
-- Additive: one nullable column. Boundaries registered before this have no copy (NULL) and must be
-- registered again to be joined. Append-only: change this schema with a new migration.

ALTER TABLE boundaries ADD COLUMN geometry_location text;
