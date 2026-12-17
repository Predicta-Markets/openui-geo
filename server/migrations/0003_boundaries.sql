-- Boundary catalog (OUG-17): reference geographies with standard codes, held by geo-server for hosts.
-- Additive: extends datasets (kind = 'boundary') and adds two tables and a scratch schema.
-- Append-only: change this schema with a new migration, never by editing this file.

-- Scratch tables for file ingest (validation and repair) live here; they are dropped after each
-- registration and swept on start-up if a crash left one behind.
CREATE SCHEMA IF NOT EXISTS bnd_scratch;

CREATE TABLE boundaries (
    id                text PRIMARY KEY REFERENCES datasets (id) ON DELETE CASCADE,
    code_field        text NOT NULL,
    code_system       text NOT NULL CHECK (code_system IN ('pcode', 'geoid', 'h3', 'custom')),
    level             text NOT NULL,
    -- A child names its parent boundary. RESTRICT: a parent with children cannot be deleted.
    parent            text REFERENCES boundaries (id) ON DELETE RESTRICT,
    parent_code_field text,
    vintage           text NOT NULL,
    name_field        text,
    unit_label        text,
    alt_names         jsonb NOT NULL DEFAULT '{}'::jsonb,
    source_name       text NOT NULL CHECK (btrim(source_name) <> ''),
    licence           text NOT NULL CHECK (btrim(licence) <> ''),
    min_zoom          integer,
    max_zoom          integer,
    repaired_count    integer NOT NULL DEFAULT 0,
    CONSTRAINT boundaries_parent_pair CHECK ((parent IS NULL) = (parent_code_field IS NULL))
);

CREATE INDEX boundaries_parent_idx ON boundaries (parent) WHERE parent IS NOT NULL;

-- One row per code: codes are unique within one boundary set, not across sets.
CREATE TABLE boundary_codes (
    boundary_id text NOT NULL REFERENCES boundaries (id) ON DELETE CASCADE,
    code        text NOT NULL,
    name        text,
    parent_code text,
    alt_names   jsonb,
    PRIMARY KEY (boundary_id, code)
);

CREATE INDEX boundary_codes_parent_idx ON boundary_codes (boundary_id, parent_code);

-- Datasets that name a boundary in geometry_ref ({"boundary": "<id>", "join_key": "<column>"}).
CREATE INDEX datasets_geometry_boundary_idx ON datasets ((geometry_ref ->> 'boundary'))
    WHERE geometry_ref IS NOT NULL;
