---
"@levdex/openui-geo": patch
---

Fix rasters stored in S3-compatible storage on a store that is not AWS. The raster sidecar read `s3://` files through GDAL's default AWS endpoint, so zonal statistics and raster tiles for a managed upload in RustFS, MinIO or similar failed with 502 "The tile service returned an error". The sidecar now points GDAL at `GEO_S3_ENDPOINT_URL` when it starts; a `AWS_S3_ENDPOINT`, `AWS_HTTPS` or `AWS_VIRTUAL_HOSTING` you set yourself is kept.
