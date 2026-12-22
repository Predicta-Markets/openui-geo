# Vector and raster maps

A map is built from **datasets**. You register a file with geo-server once, get a dataset ID back, and give that ID to a
layer. The layer fetches tiles from geo-server and draws them. Nobody, including the model, ever writes coordinates
into a component.

| Kind | What it is | Layer | Typical files |
| --- | --- | --- | --- |
| Vector | Areas (and points) with columns, coloured by one column | `VectorLayer` (areas), `PointLayer` (points), `HexLayer` (hexagon bins) | GeoJSON, GeoPackage, Shapefile zip, GeoParquet, CSV with `lat` and `lon` |
| Raster | A grid of values, such as rainfall, elevation or imagery | `RasterLayer` | GeoTIFF, Cloud-Optimized GeoTIFF (COG) |

The examples assume geo-server is running and you have a token ([Getting started](integration.md), step 1).

## Add a vector map

### 1. Register the file

Upload a file as `kind=vector`. geo-server converts it to GeoParquet in EPSG:4326 and builds vector tiles:

```sh
curl -s -X POST https://geo.example.com/v1/datasets \
  -H "Authorization: Bearer <token>" \
  -F kind=vector -F file=@wards.geojson
```

The answer has the dataset ID, for example `{"id": "ds_wards", "kind": "vector", "brief": "..."}`. Keep the `id`. To
register a file you already host instead of uploading it, send `{"url": "...", "kind": "vector"}` as JSON. See
[Storage](storage.md) for the accepted formats, URLs and how long a dataset lives (`ttl_days`, pinning).

To see the columns you can colour by, ask for the dataset's brief:

```sh
curl -s -H "Authorization: Bearer <token>" https://geo.example.com/v1/datasets/ds_wards/brief
```

### 2. Draw it

In OpenUI Lang, which is what a model writes, the arguments are positional (id, dataset, column, scale, class breaks):

```text
wards = VectorLayer("wards", "ds_wards", "change_pct", "diverging", [-5, 0, 10, 20])
legend = MapLegend("Change in registrations", "wards", "%")
root = GeoMap([36.9, -1.3], 9, "light", [wards, legend])
```

The same map as plain React:

```tsx
import { GeoMap, GeoProvider, MapLegend, VectorLayer } from "@levdex/openui-geo/core";

<GeoProvider endpoint="https://geo.example.com" token={token}>
  <GeoMap center={[36.9, -1.3]} zoom={9} height={480}>
    <VectorLayer
      id="wards"
      dataset="ds_wards"
      colorBy="change_pct"
      scale="diverging"
      breaks={[-5, 0, 10, 20]}
      label="ward_name"
    />
    <MapLegend title="Change in registrations" layer="wards" units="%" />
  </GeoMap>
</GeoProvider>;
```

Choosing how the colours work:

- **`scale`** is `sequential` (low to high), `diverging` (centred on 0, for change) or `categorical` (named groups).
- **`breaks`** are the class boundaries, both ends included. Or give `classes` (a count, a minimum and a maximum) for equal-width
  classes. Use one of them, not both.
- **Categorical** columns list their values in colour order with `categories` (up to 4).
- **`filter`** keeps only some areas, for example `{column: "county", op: "eq", value: "Nairobi"}`.
- **`label`** is the column shown on hover.

Every prop and its limits are in [Components](components.md#vectorlayer). Projected values draw with dashed outlines and a
"Projected" tag, so they never look like observed ones.

## Add a raster map

### 1. Register the grid

Upload a GeoTIFF as `kind=raster`. geo-server turns a plain GeoTIFF into a COG:

```sh
curl -s -X POST https://geo.example.com/v1/datasets \
  -H "Authorization: Bearer <token>" \
  -F kind=raster -F file=@rainfall.tif
```

A raster you already host must be an `s3://` URL, because the tile service reads only local files and `s3://` objects. An
`https://` COG is refused when it is served ([Storage](storage.md)).

### 2. Draw it

A raster needs a colormap (`blues`, `viridis`, `rdbu` or `openui`) and the value range the colours cover. Values outside
the range take the end colours:

```text
rain = RasterLayer("rain", "ds_rainfall", "blues", [0, 100], null, "mm")
legend = MapLegend("Rainfall", "rain", "mm")
root = GeoMap([36.8, -1.3], 6, "light", [rain, legend])
```

As React:

```tsx
<GeoProvider endpoint="https://geo.example.com" token={token}>
  <GeoMap center={[36.8, -1.3]} zoom={6} height={480}>
    <RasterLayer id="rain" dataset="ds_rainfall" colormap="blues" range={[0, 100]} units="mm" />
    <MapLegend title="Rainfall" layer="rain" units="mm" />
  </GeoMap>
</GeoProvider>
```

`opacity`, `minZoom` and `maxZoom` work as on every layer. Every prop is in [Components](components.md#rasterlayer).

## Put them together

Layers stack in the order you list them, or by `order`. A raster under an outline of areas is a common pair:

```text
rain = RasterLayer("rain", "ds_rainfall", "blues", [0, 100], null, "mm")
wards = VectorLayer("wards", "ds_wards", "households", "sequential", [0, 500, 1000, 2000])
legend = MapLegend("Households", "wards")
root = GeoMap([36.8, -1.3], 9, "light", [rain, wards, legend])
```

Add a `LayerControl` so people can switch layers on and off, and a `TimeSlider` or `ScenarioControl` for datasets with
periods and scenarios. Controls never call a model.

### Colour areas by a raster

To summarise a raster per area, for example average rainfall per ward, ask for zonal statistics. The `raster_stats` tool, or
`POST /v1/raster/{id}/stats`, computes `mean`, `min`, `max`, `sum`, `count`, `p10` and `p90` of one raster band
over a set of areas. The result is a new dataset keyed by the area code, which a `VectorLayer` can colour. See
[LLM surface](llm-surface.md#zonal-statistics) for the limits.

## When it does not draw

A layer that cannot load shows a small error card on the map instead of failing the whole answer, with an "Ask again"
button when your app handles `onRetry`. The usual causes are a dataset ID that has expired (see time to live in
[Storage](storage.md)), a column name that is not in the dataset, or a token that geo-server rejects.
