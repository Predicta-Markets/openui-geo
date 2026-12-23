---
"@levdex/openui-geo": patch
---

Fix `PointLayer` and `HexLayer` throwing "Cannot read properties of undefined (reading 'height')" on every frame with maplibre-gl 6. deck.gl 9 reads `map.transform`, which maplibre-gl 6 removed; `GeoMap` now supplies the fields deck reads when the map has no `transform`.
