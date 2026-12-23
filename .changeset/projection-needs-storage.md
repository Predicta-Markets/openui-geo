---
"@levdex/openui-geo": patch
---

`POST /v1/projections` now needs managed storage. A geo-server without the `GEO_S3_*` settings answers 503 "managed storage is not configured" instead of registering a projection that cannot be queried.
