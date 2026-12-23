---
"@levdex/openui-geo": patch
---

Fix `MapLegend` clipping its last label when the numbers are large or have units, for example "7,600/km²". The card keeps its 212 px minimum width and now grows to fit its labels.
