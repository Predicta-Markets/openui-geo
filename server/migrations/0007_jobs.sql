-- Asynchronous dataset registration jobs. Append-only: change this schema with a new migration, never by editing this file.
-- Jobs run in-process; a job left `running` by a restart is marked `failed` at startup.
CREATE TABLE jobs (
    id          text PRIMARY KEY,
    host        text NOT NULL,
    status      text NOT NULL CHECK (status IN ('running', 'succeeded', 'failed')),
    dataset_id  text REFERENCES datasets (id) ON DELETE SET NULL,
    -- { "code", "message", "detail" } when status is failed.
    error       jsonb,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX jobs_host_idx ON jobs (host);

-- Nullable and additive: the PMTiles companion of a converted vector dataset (a stored file, for drawing).
ALTER TABLE datasets ADD COLUMN tiles_path text;
