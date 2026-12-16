-- Dataset registry. Append-only: change this schema with a new migration, never by editing this file.
CREATE TABLE datasets (
    id           text PRIMARY KEY,
    kind         text NOT NULL CHECK (kind IN ('vector', 'points', 'raster', 'table', 'projection', 'boundary')),
    source       text NOT NULL CHECK (source IN ('duckdb', 'postgis', 'titiler', 'pmtiles')),
    name         text NOT NULL,
    location     text NOT NULL,
    -- { "dataset_id": "...", "join_key": "..." } for tables that join to a geometry dataset.
    geometry_ref jsonb,
    -- Source CRS, for example EPSG:21037. Stored geometry is EPSG:4326 (or 3857 for tiles).
    crs_source   text,
    -- { "columns": [ { "name", "type", "unit"? } ] }
    schema       jsonb NOT NULL DEFAULT '{"columns": []}'::jsonb,
    provenance   jsonb NOT NULL DEFAULT '{}'::jsonb,
    owner_host   text NOT NULL,
    expires_at   timestamptz,
    pinned       boolean NOT NULL DEFAULT false,
    -- true when geo-server owns the stored file, so expiry may remove it.
    managed      boolean NOT NULL DEFAULT false,
    -- Brief inputs, written at registration: no request-time data read is needed.
    row_count    bigint,
    -- [west, south, east, north] in EPSG:4326.
    extent       double precision[],
    -- { "samples": [ {row} ], "columns": { "<numeric column>": { "min", "max", "mean" } } }
    stats        jsonb,
    created_at   timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT datasets_id_prefix CHECK (
        (kind IN ('vector', 'points', 'raster', 'table') AND id LIKE 'ds\_%')
        OR (kind = 'projection' AND id LIKE 'proj\_%')
        OR (kind = 'boundary' AND id LIKE 'bnd\_%')
    ),
    CONSTRAINT datasets_extent_len CHECK (extent IS NULL OR array_length(extent, 1) = 4)
);

CREATE INDEX datasets_owner_host_idx ON datasets (owner_host);
CREATE INDEX datasets_kind_idx ON datasets (kind);
CREATE INDEX datasets_expires_at_idx ON datasets (expires_at) WHERE expires_at IS NOT NULL;

-- Read-only access for another host.
CREATE TABLE dataset_grants (
    dataset_id text NOT NULL REFERENCES datasets (id) ON DELETE CASCADE,
    host       text NOT NULL,
    PRIMARY KEY (dataset_id, host)
);
