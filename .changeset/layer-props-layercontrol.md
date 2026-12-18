---
"@predicta-markets/openui-geo": minor
---

Add shared layer props to every layer (`opacity`, `visible`, `order`, `beforeLabels`, `minZoom`, `maxZoom`) and the `LayerControl` panel. Layers draw in one stack: `beforeLabels` layers sit under the basemap labels, and the panel toggles, fades and reorders layers locally, with no request and no model call. Every change is additive; the existing layer `id` rules are unchanged, and a duplicate layer id on one map is now reported.
