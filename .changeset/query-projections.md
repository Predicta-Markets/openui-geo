---
"@levdex/openui-geo": patch
---

geo-server keeps a Parquet copy of each registered projection, so `POST /v1/query` can read `proj_` datasets and the change, time slider, scenario and uncertainty components work against a stock server. Projections registered before this release have no copy and must be registered again.
