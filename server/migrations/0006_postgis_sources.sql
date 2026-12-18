-- Live PostGIS sources (OUG-23). Additive: existing rows keep NULL, so geo_data datasets keep their behaviour.
ALTER TABLE datasets
    -- Name of a server-configured PostGIS connection (GEO_PG_CONNECTIONS). NULL for geo_data datasets.
    ADD COLUMN connection text CHECK (connection IS NULL OR connection ~ '^[a-z0-9_]+$'),
    -- Seconds a tile may be cached. NULL falls back to the connection's default, then 60.
    ADD COLUMN max_age integer CHECK (max_age IS NULL OR max_age BETWEEN 1 AND 86400);
