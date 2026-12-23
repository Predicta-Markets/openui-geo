# @levdex/openui-geo

## 0.6.5

### Patch Changes

- 5524fa4: `POST /v1/projections` now needs managed storage. A geo-server without the `GEO_S3_*` settings answers 503 "managed storage is not configured" instead of registering a projection that cannot be queried.

## 0.6.4

### Patch Changes

- a108696: geo-server keeps a Parquet copy of each registered projection, so `POST /v1/query` can read `proj_` datasets and the change, time slider, scenario and uncertainty components work against a stock server. Projections registered before this release have no copy and must be registered again.

## 0.6.3

### Patch Changes

- 3c5c58a: Fix `PointLayer` and `HexLayer` throwing "Cannot read properties of undefined (reading 'height')" on every frame with maplibre-gl 6. deck.gl 9 reads `map.transform`, which maplibre-gl 6 removed; `GeoMap` now supplies the fields deck reads when the map has no `transform`.
- c78d8cb: Read the `geometry_ref` that geo-server stores for a projection joined to a catalogue boundary (`{ boundary, join_key }`). Before, `ChangeLayer` and the other projection components failed with "This projection names no boundary set" on a projection registered with `POST /v1/projections` against a boundary.

## 0.6.2

### Patch Changes

- 120e06d: Fix `MapLegend` clipping its last label when the numbers are large or have units, for example "7,600/km²". The card keeps its 212 px minimum width and now grows to fit its labels.
- 0944145: Fix rasters stored in S3-compatible storage on a store that is not AWS. The raster sidecar read `s3://` files through GDAL's default AWS endpoint, so zonal statistics and raster tiles for a managed upload in RustFS, MinIO or similar failed with 502 "The tile service returned an error". The sidecar now points GDAL at `GEO_S3_ENDPOINT_URL` when it starts; a `AWS_S3_ENDPOINT`, `AWS_HTTPS` or `AWS_VIRTUAL_HOSTING` you set yourself is kept.
- 7f36f70: Fix a layer failing with "Style is not done loading" when its data arrives before the basemap style has loaded. This showed up on fast connections with a `RasterLayer`. `GeoMap` now waits for the first style and draws the layer after it.

## 0.6.1

### Patch Changes

- e9214e5: Fix the prompt fragment listing component props alphabetically. OpenUI Lang arguments are positional, so a model that followed the signature `GeoMap(basemap?, center?, children?, zoom?)` wrote the centre into the basemap and got "basemap: Invalid option". The contract now records each component's props in positional order (`args`), and the fragment lists them that way: `GeoMap(center?, zoom?, basemap?, children?)`.

## 0.6.0

### Minor Changes

- 62a8049: geo-server: `POST /v1/query` accepts `geometry_ref: {boundary, join_key}` together with `materialize: true`. The written table is registered keyed to that boundary, so a table that already holds the boundary's codes can go straight to `VectorLayer` as its `dataset`. Every value of `join_key` must be a code of the boundary, or the answer is `422` `unknown_boundary_codes` and nothing is written.

### Patch Changes

- 0504f0c: geo-server: `POST /v1/geographies/match` now matches a value that is the boundary's own code, such as `KEN-890`, exactly (status `auto`, confidence 1). It used to look at names only, so a column that already held the codes came back with every row unmatched. Codes are exact only: a near miss on a code is never suggested.

## 0.5.0

### Minor Changes

- bec562e: geo-server: SQL queries, spatial joins and reaggregation can now read a dataset whose file is at an `s3://` location, that is a managed upload or a registered `s3://` URL. They used to answer 422 "stored at a remote location; only local datasets can be queried for now", so a table a host registered could not be matched to a boundary. geo-server copies the file into a local cache (`GEO_QUERY_CACHE_DIR`, `GEO_QUERY_CACHE_MAX_FILE_BYTES`, `GEO_QUERY_CACHE_MAX_BYTES`, `GEO_QUERY_CACHE_TTL_SECS`) and the query reads the copy. The image sets the folder to `/var/lib/geo-server/query-cache`.

## 0.4.4

### Patch Changes

- 50ad267: MapLegend: the numeric ramp keeps a gap between its labels, so wide values such as `50,000` and `100,000` no longer run together. VectorLayer: the empty highlight filter is a valid MapLibre expression, so loading a map no longer logs "string expected, number found".

## 0.4.3

### Patch Changes

- ab0006b: geo-server: a vector dataset registered by upload (GeoJSON, Shapefile zip, GeoPackage) now serves vector tiles. `GET /v1/tiles/{id}.json` used to answer 404 "no vector tiles" for it, so a `VectorLayer` could not draw an uploaded file.

## 0.4.2

### Patch Changes

- c1e17b3: geo-server image: when the container starts as root (for example Railway with `RAILWAY_RUN_UID=0`, whose volumes are root-owned), the entrypoint creates the data folders under `/var/lib/geo-server`, gives them to the `geo` user and drops root before starting anything.

## 0.4.1

### Patch Changes

- cccc88a: geo-server: boundary sets can be registered from a zipped Shapefile (`.zip`) or KML (`.kml`), and a boundary file in a projected CRS (UTM, Web Mercator) is moved to EPSG:4326 instead of refused.

## 0.4.0

### Minor Changes

- a0dfef5: Add the optional `levels` prop to VectorLayer: 2 to 4 boundary IDs, coarse to fine. The layer switches between them by zoom, with a short cross-fade, so the model writes one layer. Each level's labels come from the catalog's name field, and the legend title shows the level on show ("Wards", "Counties"). `dataset` is the data at the finest level; each coarser level shows values summed up from it by parent links, labelled "Rolled up" (not estimated). Projected data, `extraFilter` and a mismatched level or vintage are refused with `invalid_props`. Additive: a layer without `levels` is unchanged.

## 0.3.0

### Minor Changes

- 2031d5b: Add the HexLayer component: points from a dataset or a read-only query, aggregated to H3 cells on geo-server (`resolution` 4 to 10, `metric`, `aggregation` count, sum, mean or max). The server loads DuckDB's `h3` community extension at start-up; HexLayer needs it, and only HexLayer's queries fail without it.
- 01095a3: Add the UncertaintyLayer component: shows where a projection is uncertain, so a wide low-to-high range is visible on the map as well as in the table. Areas whose relative width, (high − low) / value, is above a threshold are hatched (`style` `hatch`, the default) or faded in proportion to their width (`style` `fade`). Props: `dataset` (a projection ID), `lowField` and `highField` (default `low` and `high`), `style`, `threshold` (default the 75th percentile of the areas' widths) and `period`, `scenario` and the shared layer props. It follows the map's period and scenario, and draws nothing, with no error, for an observed period that has no range. A "Wide scenario range" key appears in MapLegend while the layer is visible. It is registered with OpenUI and in the contract snapshot. ChangeLayer's labels now stay above every other layer drawn above the basemap labels, so the hatch or fade lightens only the fill and never covers the text.

## 0.2.0

### Minor Changes

- ffda53e: Add a contract version check. The package now knows the contract version it expects: its own version's major.minor, derived from `package.json` at build time. `GeoProvider` reads `GET /v1/version` once per endpoint, and when the server's `contract_version` differs in major.minor it logs one `console.warn` and exposes the mismatch through the new `useContractMismatch()` hook. The new `ContractVersionNotice` component shows that mismatch on the page and renders nothing when the versions match. A failed or unauthorized `/v1/version` call is silent. `CONTRACT_VERSION` and `checkContractVersion()` are exported from `@levdex/openui-geo/core`, and `GeoClient` gains `getVersion()`.

## 0.1.0

### Minor Changes

- 9138afd: Add the ChangeLayer component: a projection joined to its boundary set, each area coloured by its change between a baseline period and the period shown, on a diverging blue–orange ramp centred on 0, with signed labels (for example "Ward 2 +41%"). Props: `dataset` (a projection ID), `baselinePeriod`, `period` (else the map's period, else the latest), `scenario` (default `baseline`), `measure` (`absolute` or `percent`) and the shared layer props. It is registered with OpenUI and in the contract snapshot.

  Projected values now look different from observed ones everywhere: a dashed outline, a "Projected" tag (on the map, top centre, and in the legend), and "projected" in tooltips and aria text. The mark follows `is_projected` for the period shown, so an observed period shows none. VectorLayer decides this per period rather than from the dataset kind; the kind is only the fallback while the periods are unknown. The VectorLayer and MapLegend props are unchanged; the legend's `Projected values` key is drawn from the same rule.

- 54a7248: Add the FeatureTable component: a table of formatted numbers from a dataset or a read-only query, sorted and limited (10 rows by default). Rows link to the map features of the same dataset in the same answer, both ways (hover or focus). Wrap each answer in `GeoAnswer` for the links to work.

  A click on a map feature sends the OpenUI action `geo.select`. It is passed to `triggerAction` as `{type: "geo.select", params}` with the human-readable label `Selected <feature_id>`. A host reads `event.type === "geo.select"` and `event.params`, which is `{dataset, feature_id, period?, scenario?}`. `period` and `scenario` are absent until those controls land. The `geo.retry` action is unchanged.

- 1c8028e: Add the `GeographyMatchReview` component: the values of a column that did not match a code of the geography, with a suggestion and a confidence. Accept, choose a code, or leave a row out; each decision updates the join on geo-server and fires `geo.match.resolved`. The component takes a join ID only.
- 81b0304: Add the GeoMap component, its OpenUI registration and the first component contract snapshot.
- 348dc88: Add shared layer props to every layer (`opacity`, `visible`, `order`, `beforeLabels`, `minZoom`, `maxZoom`) and the `LayerControl` panel. Layers draw in one stack: `beforeLabels` layers sit under the basemap labels, and the panel toggles, fades and reorders layers locally, with no request and no model call. Every change is additive; the existing layer `id` rules are unchanged, and a duplicate layer id on one map is now reported.
- c575d16: Add `getGeoPrompt` and `getGeoTools`: fetch the prompt fragment for the map components and the tool definitions (OpenAI, Anthropic or MCP format) from geo-server, so a host can give its LLM the components and tools without writing glue.
- ea6485c: Add the PointLayer component: points from a dataset or a read-only query, sized by `radiusBy`, coloured by `colorBy`, with a tooltip. Adds `usePointQuery` and `queryPoints` to the core client, which read WKB points from Arrow results without per-row objects.
- 62394c2: Add the RasterLayer component: draws a raster dataset with a named colormap (`blues`, `viridis`, `rdbu`, `openui`) and a fixed `range`, with an optional `bandExpression` and `units`. The layer draws from geo-server's raster TileJSON and sits in the layer stack. MapLegend shows a continuous gradient for a raster layer, with the range's minimum, midpoint and maximum and the units; its legend colours approximate the server's colormaps.

  Also a type change in core: `VectorLayerMeta` gains `kind: "vector"`, so a host that builds that meta by hand must add it. The new `RasterLayerMeta` and `LayerMeta` union carry `kind: "raster"`. The MapLegend `layer` prop now names a VectorLayer or a RasterLayer id. The contract change is additive.

- 6641d24: Add `ScenarioCompare` (swipe with a draggable divider, or two maps side by side with a shared view) to compare two layer configs on one view, and `ScenarioControl`, a Low / Baseline / High switch for one map. A side is a dataset ID with a scenario or a period (a year or date). Switching is local: it never calls the model and never registers a dataset. Every change is additive.
- a46ca05: Add the `TimeSlider` control. It steps through a dataset's periods (years, or ISO dates) and sets the period on every vector layer bound to that dataset. Observed periods draw solid and projected periods dashed, with a "Projected" tag. Stepping filters the layers locally: no request per step beyond one brief read per dataset, and no model call. The new `dataset`, `periodField`, `autoplay`, `step` and `initial` props are all optional except `dataset`, so the change is additive.
- a5c680d: Add the VectorLayer component (colours a vector dataset by a numeric or categorical column, with sequential, diverging or categorical scales) and the MapLegend component (a legend for one VectorLayer). Both are registered with OpenUI and in the contract snapshot. The scale colours come from one palette, checked for legibility and deuteranopia.

  VectorLayer also takes `categories` (1 to 4 unique values, all text or all whole numbers), which the ticket's prop list does not name: a categorical scale needs its category values to colour and label them.

## 0.1.0

### Minor Changes

- 9138afd: Add the ChangeLayer component: a projection joined to its boundary set, each area coloured by its change between a baseline period and the period shown, on a diverging blue–orange ramp centred on 0, with signed labels (for example "Ward 2 +41%"). Props: `dataset` (a projection ID), `baselinePeriod`, `period` (else the map's period, else the latest), `scenario` (default `baseline`), `measure` (`absolute` or `percent`) and the shared layer props. It is registered with OpenUI and in the contract snapshot.

  Projected values now look different from observed ones everywhere: a dashed outline, a "Projected" tag (on the map, top centre, and in the legend), and "projected" in tooltips and aria text. The mark follows `is_projected` for the period shown, so an observed period shows none. VectorLayer decides this per period rather than from the dataset kind; the kind is only the fallback while the periods are unknown. The VectorLayer and MapLegend props are unchanged; the legend's `Projected values` key is drawn from the same rule.

- 54a7248: Add the FeatureTable component: a table of formatted numbers from a dataset or a read-only query, sorted and limited (10 rows by default). Rows link to the map features of the same dataset in the same answer, both ways (hover or focus). Wrap each answer in `GeoAnswer` for the links to work.

  A click on a map feature sends the OpenUI action `geo.select`. It is passed to `triggerAction` as `{type: "geo.select", params}` with the human-readable label `Selected <feature_id>`. A host reads `event.type === "geo.select"` and `event.params`, which is `{dataset, feature_id, period?, scenario?}`. `period` and `scenario` are absent until those controls land. The `geo.retry` action is unchanged.

- 1c8028e: Add the `GeographyMatchReview` component: the values of a column that did not match a code of the geography, with a suggestion and a confidence. Accept, choose a code, or leave a row out; each decision updates the join on geo-server and fires `geo.match.resolved`. The component takes a join ID only.
- 81b0304: Add the GeoMap component, its OpenUI registration and the first component contract snapshot.
- 348dc88: Add shared layer props to every layer (`opacity`, `visible`, `order`, `beforeLabels`, `minZoom`, `maxZoom`) and the `LayerControl` panel. Layers draw in one stack: `beforeLabels` layers sit under the basemap labels, and the panel toggles, fades and reorders layers locally, with no request and no model call. Every change is additive; the existing layer `id` rules are unchanged, and a duplicate layer id on one map is now reported.
- c575d16: Add `getGeoPrompt` and `getGeoTools`: fetch the prompt fragment for the map components and the tool definitions (OpenAI, Anthropic or MCP format) from geo-server, so a host can give its LLM the components and tools without writing glue.
- ea6485c: Add the PointLayer component: points from a dataset or a read-only query, sized by `radiusBy`, coloured by `colorBy`, with a tooltip. Adds `usePointQuery` and `queryPoints` to the core client, which read WKB points from Arrow results without per-row objects.
- 62394c2: Add the RasterLayer component: draws a raster dataset with a named colormap (`blues`, `viridis`, `rdbu`, `openui`) and a fixed `range`, with an optional `bandExpression` and `units`. The layer draws from geo-server's raster TileJSON and sits in the layer stack. MapLegend shows a continuous gradient for a raster layer, with the range's minimum, midpoint and maximum and the units; its legend colours approximate the server's colormaps.

  Also a type change in core: `VectorLayerMeta` gains `kind: "vector"`, so a host that builds that meta by hand must add it. The new `RasterLayerMeta` and `LayerMeta` union carry `kind: "raster"`. The MapLegend `layer` prop now names a VectorLayer or a RasterLayer id. The contract change is additive.

- 6641d24: Add `ScenarioCompare` (swipe with a draggable divider, or two maps side by side with a shared view) to compare two layer configs on one view, and `ScenarioControl`, a Low / Baseline / High switch for one map. A side is a dataset ID with a scenario or a period (a year or date). Switching is local: it never calls the model and never registers a dataset. Every change is additive.
- a46ca05: Add the `TimeSlider` control. It steps through a dataset's periods (years, or ISO dates) and sets the period on every vector layer bound to that dataset. Observed periods draw solid and projected periods dashed, with a "Projected" tag. Stepping filters the layers locally: no request per step beyond one brief read per dataset, and no model call. The new `dataset`, `periodField`, `autoplay`, `step` and `initial` props are all optional except `dataset`, so the change is additive.
- a5c680d: Add the VectorLayer component (colours a vector dataset by a numeric or categorical column, with sequential, diverging or categorical scales) and the MapLegend component (a legend for one VectorLayer). Both are registered with OpenUI and in the contract snapshot. The scale colours come from one palette, checked for legibility and deuteranopia.

  VectorLayer also takes `categories` (1 to 4 unique values, all text or all whole numbers), which the ticket's prop list does not name: a categorical scale needs its category values to colour and label them.
