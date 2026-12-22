---
"@levdex/openui-geo": minor
---

geo-server: SQL queries, spatial joins and reaggregation can now read a dataset whose file is at an `s3://` location, that is a managed upload or a registered `s3://` URL. They used to answer 422 "stored at a remote location; only local datasets can be queried for now", so a table a host registered could not be matched to a boundary. geo-server copies the file into a local cache (`GEO_QUERY_CACHE_DIR`, `GEO_QUERY_CACHE_MAX_FILE_BYTES`, `GEO_QUERY_CACHE_MAX_BYTES`, `GEO_QUERY_CACHE_TTL_SECS`) and the query reads the copy. The image sets the folder to `/var/lib/geo-server/query-cache`.
