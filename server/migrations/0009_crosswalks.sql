-- Crosswalks (OUG-31): weights that move values from one boundary to another.
-- Append-only: change this schema with a new migration, never by editing this file.

CREATE TABLE crosswalks (
    id            text PRIMARY KEY CHECK (id LIKE 'cw\_%' AND length(id) > 3),
    owner_host    text NOT NULL CHECK (btrim(owner_host) <> ''),
    from_boundary text NOT NULL REFERENCES boundaries (id) ON DELETE CASCADE,
    to_boundary   text NOT NULL REFERENCES boundaries (id) ON DELETE CASCADE,
    -- area: computed from boundary geometry; population and custom: host-supplied shares of the source.
    weights       text NOT NULL CHECK (weights IN ('area', 'population', 'custom')),
    -- True when the weights were computed from tiles, so areas are quantised to the zoom below.
    approximate   boolean NOT NULL DEFAULT false,
    zoom          integer CHECK (zoom IS NULL OR zoom BETWEEN 0 AND 22),
    created_at    timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX crosswalks_pair_idx ON crosswalks (owner_host, from_boundary, to_boundary, weights);

-- One row per (source code, target code) pair. weight is the share of the source that lands in the
-- target. overlap is the intersection area in square metres (EPSG:6933), present for area crosswalks.
CREATE TABLE crosswalk_weights (
    crosswalk_id text NOT NULL REFERENCES crosswalks (id) ON DELETE CASCADE,
    from_code    text NOT NULL,
    to_code      text NOT NULL,
    weight       double precision NOT NULL CHECK (weight >= 0 AND weight < 'Infinity'),
    overlap      double precision CHECK (overlap IS NULL OR (overlap >= 0 AND overlap < 'Infinity')),
    PRIMARY KEY (crosswalk_id, from_code, to_code)
);

CREATE INDEX crosswalk_weights_to_idx ON crosswalk_weights (crosswalk_id, to_code);
