---
"@levdex/openui-geo": patch
---

Fix zonal statistics (`POST /v1/raster/{id}/stats`) on a raster stored in S3-compatible storage. The sidecar read the raster through GDAL's default AWS endpoint, so a managed upload in RustFS, MinIO or similar failed with 502 "The tile service returned an error". It now reads from the configured `GEO_S3_ENDPOINT_URL`.
