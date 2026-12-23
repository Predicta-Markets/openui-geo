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

Drawn by the example app against a real geo-server, from the eight Kenya provinces with an `area_km2` column:

![A choropleth of Kenya's eight provinces coloured by area, with a legend in square kilometres](design/examples/vector-map-kenya-provinces.png)

The source file has one row per province: `pcode`, `province` and `area_km2`. The layer above is
`VectorLayer` with `colorBy="area_km2"`, `scale="sequential"`, `breaks={[0, 50000, 100000, 200000]}` and `label="province"`.
Every area needs a `pcode` column holding its code. Layers use it to pick out the area under the pointer, so a file
without one is refused with "The tiles have no column pcode", naming the columns it did find.

The same layer inside a real app. This is LevDex answering "map the area of each Kenyan province" with `@levdex/openui-geo` 0.6.2 against a production geo-server: the model chose the dataset, columns and breaks, and the host drew the totals and the bar chart around the map.

![A LevDex dashboard with three totals, a bar chart of area by province and below it the map of Kenya's provinces shaded by area, with a legend from 0 to 200,000 square kilometres](design/examples/levdex-kenya-provinces-dashboard.png)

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

A raster uploaded to managed storage is read by the tile service from `s3://`, so the service's allow-list has to include
your bucket: set `GEO_RASTER_ALLOWED_PREFIXES=s3://<bucket>/` and, for a non-AWS store such as rustfs or MinIO, the
GDAL settings `AWS_S3_ENDPOINT`, `AWS_HTTPS` and `AWS_VIRTUAL_HOSTING`. Without the prefix every tile answers 400.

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

Drawn the same way, from the 48 by 36 cell synthetic rainfall grid in `testdata/`:

![A blue gradient raster of synthetic rainfall over Nairobi, with a legend from 0 to 100 mm](design/examples/raster-map-rainfall.png)

Raster tiles are not signed, so the browser has to reach them through a route that adds your bearer token. A host
does this with a small proxy on its own server, and sets `GEO_PUBLIC_URL` to the proxy so the TileJSON points at it.
The same proxy keeps the token out of the browser for every other request too.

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

## A worked example: population by area in four countries

This puts both halves together with public data: a country's areas, and a population grid summarised over them. The
images below were drawn by the example app from a running geo-server, with the steps in this section.

**1. Register the areas.** One boundary for each country, with its source and licence recorded:

```sh
curl -s -X POST https://geo.example.com/v1/boundaries \
  -H "Authorization: Bearer <token>" \
  -F id=bnd_ug_districts_2020 -F level=adm2 -F vintage=2020 \
  -F code_field=code -F code_system=custom -F name_field=name -F unit_label=district \
  -F source="geoBoundaries" -F licence="Public Domain" \
  -F file=@uganda-districts.geojson
```

**2. Register the grid.** A WorldPop 1 km population-count GeoTIFF, uploaded as `kind=raster` as in
[Add a raster map](#add-a-raster-map). Each cell holds people per square kilometre.

**3. Summarise the grid over the areas.** Ask for the mean cell value of each area, which is its population density:

```sh
curl -s -X POST https://geo.example.com/v1/raster/<raster id>/stats \
  -H "Authorization: Bearer <token>" -H "Content-Type: application/json" \
  -d '{"zones": "bnd_ug_districts_2020", "stats": ["mean", "sum"]}'
```

The answer is a table dataset with a `code`, a `mean` and a `sum` for each area, joined to the boundary. Population
is the `sum`, density is the `mean`.

**4. Draw it.**

```text
density = VectorLayer("density", "<stats dataset id>", "mean", "sequential", [0, 100, 200, 300, 500, 7600])
legend = MapLegend("Population density, 2020", "density", "/km²")
root = GeoMap([32.3, 1.3], 6, "light", [density, legend])
```

Uganda, by district (151 areas):

![Uganda's districts shaded by population density, from under 100 to 7,600 people per square kilometre, densest around Kampala and the east](design/examples/population-density-uganda-districts.png)

Kenya, by county:

![Kenya's 47 counties shaded by population density, densest in Nairobi, Mombasa and the western highlands](design/examples/population-density-kenya-counties.png)

Tanzania, by region:

![Tanzania's regions shaded by population density, densest around Dar es Salaam and Zanzibar](design/examples/population-density-tanzania-regions.png)

Nigeria, by state:

![Nigeria's 37 states shaded by population density, densest in Lagos and the south east](design/examples/population-density-nigeria-states.png)

The grid itself is a `RasterLayer` over the same data, with `colormap` `viridis` and `range` `[0, 300]`. Cells above the
range take the end colour:

![Kenya's population grid, with dense yellow areas around Lake Victoria, Nairobi and the coast](design/examples/population-grid-kenya.png)

**Data and licences.** These come from the sources' own terms, so check them again for any other use:

- Population: [WorldPop](https://www.worldpop.org), 2020 1 km population counts (`ppp_2020_1km_Aggregated`), CC BY 4.0.
- Boundaries: [geoBoundaries](https://www.geoboundaries.org) (gbOpen). Kenya counties: Public Domain (RCMRD GeoPortal).
  Uganda districts: Public Domain. Tanzania regions: ODbL 1.0, © OpenStreetMap contributors. Nigeria states: CC BY 4.0 (GRID3).
- Basemap: none. These images draw on a blank background, so there is no map-tile licence to credit.

## When it does not draw

A layer that cannot load shows a small error card on the map instead of failing the whole answer, with an "Ask again"
button when your app handles `onRetry`. The usual causes are a dataset ID that has expired (see time to live in
[Storage](storage.md)), a column name that is not in the dataset, or a token that geo-server rejects.
