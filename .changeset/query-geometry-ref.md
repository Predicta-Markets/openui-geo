---
"@levdex/openui-geo": minor
---

geo-server: `POST /v1/query` accepts `geometry_ref: {boundary, join_key}` together with `materialize: true`. The written table is registered keyed to that boundary, so a table that already holds the boundary's codes can go straight to `VectorLayer` as its `dataset`. Every value of `join_key` must be a code of the boundary, or the answer is `422` `unknown_boundary_codes` and nothing is written.
