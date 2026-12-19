---
"@predicta-markets/openui-geo": minor
---

Add the RasterLayer component: draws a raster dataset with a named colormap (`blues`, `viridis`, `rdbu`, `openui`) and a fixed `range`, with an optional `bandExpression` and `units`. The layer draws from geo-server's raster TileJSON and sits in the layer stack. MapLegend shows a continuous gradient for a raster layer, with the range's minimum, midpoint and maximum and the units; its legend colours approximate the server's colormaps.

Also a type change in core: `VectorLayerMeta` gains `kind: "vector"`, so a host that builds that meta by hand must add it. The new `RasterLayerMeta` and `LayerMeta` union carry `kind: "raster"`. The MapLegend `layer` prop now names a VectorLayer or a RasterLayer id. The contract change is additive.
