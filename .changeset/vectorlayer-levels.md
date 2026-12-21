---
"@levdex/openui-geo": minor
---

Add the optional `levels` prop to VectorLayer: 2 to 4 boundary IDs, coarse to fine. The layer switches between them by zoom, with a short cross-fade, so the model writes one layer. Each level's labels come from the catalog's name field, and the legend title shows the level on show ("Wards", "Counties"). `dataset` is the data at the finest level; each coarser level shows values summed up from it by parent links, labelled "Rolled up" (not estimated). Projected data, `extraFilter` and a mismatched level or vintage are refused with `invalid_props`. Additive: a layer without `levels` is unchanged.
