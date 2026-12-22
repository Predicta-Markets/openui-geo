---
"@levdex/openui-geo": patch
---

geo-server: `POST /v1/geographies/match` now matches a value that is the boundary's own code, such as `KEN-890`, exactly (status `auto`, confidence 1). It used to look at names only, so a column that already held the codes came back with every row unmatched. Codes are exact only: a near miss on a code is never suggested.
