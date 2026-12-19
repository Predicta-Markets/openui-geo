---
"@predicta-markets/openui-geo": minor
---

Add the HexLayer component: points from a dataset or a read-only query, aggregated to H3 cells on geo-server (`resolution` 4 to 10, `metric`, `aggregation` count, sum, mean or max). The server loads DuckDB's `h3` community extension at start-up; HexLayer needs it, and only HexLayer's queries fail without it.
