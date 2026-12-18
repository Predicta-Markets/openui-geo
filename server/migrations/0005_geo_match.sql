-- Geography matches (OUG-29): the decision for each distinct value of a join's source column.
-- Additive: one new table. Append-only: change this schema with a new migration, never by editing
-- this file. The table lives in `public`, outside `geo_data`, so the query role cannot read it; a
-- join's in-join rows are copied to its own `geo_data.match_<id>` table, which is what is queryable.
CREATE TABLE match_rows (
    join_id      text NOT NULL REFERENCES datasets (id) ON DELETE CASCADE,
    source_value text NOT NULL,
    code         text,
    confidence   double precision,
    -- [ { "code", "name", "score" } ], at most three, best first.
    candidates   jsonb NOT NULL DEFAULT '[]'::jsonb,
    row_count    bigint NOT NULL,
    status       text NOT NULL CHECK (status IN ('auto', 'suggested', 'accepted', 'chosen', 'left_out', 'unmatched')),
    PRIMARY KEY (join_id, source_value)
);
