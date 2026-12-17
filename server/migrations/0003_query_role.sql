-- Read-only access for model-written SQL on PostGIS datasets. Additive: no change to existing tables.
-- Datasets with source=postgis live in schema geo_data. The query path runs `SET LOCAL ROLE geo_query_ro`,
-- which can read only that schema (and use PostGIS functions), never the registry tables.
-- Tables created later by the migrating role are covered by the default privileges below; tables created
-- by any other role need an explicit `GRANT SELECT ON ... TO geo_query_ro`.
CREATE SCHEMA IF NOT EXISTS geo_data;

-- Role changes are cluster-wide: parallel migrations of several databases (tests) can collide with
-- "tuple concurrently updated", so each role statement is retried a few times.
DO $$
DECLARE
    attempt int := 0;
BEGIN
    LOOP
        BEGIN
            IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'geo_query_ro') THEN
                CREATE ROLE geo_query_ro NOLOGIN;
            END IF;
            ALTER ROLE geo_query_ro SET statement_timeout = '10s';
            -- The connecting role must be a member so that SET LOCAL ROLE works.
            EXECUTE format('GRANT geo_query_ro TO %I', current_user);
            EXIT;
        EXCEPTION WHEN duplicate_object OR internal_error OR unique_violation THEN
            attempt := attempt + 1;
            IF attempt >= 40 THEN
                RAISE;
            END IF;
            PERFORM pg_sleep(0.05 * attempt);
        END;
    END LOOP;
END
$$;

GRANT USAGE ON SCHEMA geo_data TO geo_query_ro;
GRANT SELECT ON ALL TABLES IN SCHEMA geo_data TO geo_query_ro;
ALTER DEFAULT PRIVILEGES IN SCHEMA geo_data GRANT SELECT ON TABLES TO geo_query_ro;
