---
"@levdex/openui-geo": patch
---

geo-server: a vector dataset registered by upload (GeoJSON, Shapefile zip, GeoPackage) now serves vector tiles. `GET /v1/tiles/{id}.json` used to answer 404 "no vector tiles" for it, so a `VectorLayer` could not draw an uploaded file.
