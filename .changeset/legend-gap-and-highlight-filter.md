---
"@levdex/openui-geo": patch
---

MapLegend: the numeric ramp keeps a gap between its labels, so wide values such as `50,000` and `100,000` no longer run together. VectorLayer: the empty highlight filter is a valid MapLibre expression, so loading a map no longer logs "string expected, number found".
