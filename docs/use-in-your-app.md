# Use in your app

The components work without OpenUI. Import them from `@levdex/openui-geo/core` and render them as React
elements. That is useful for a fixed map page, for tests, and for a map your own code (not a model) composes.
The data rules are the same: components take a dataset ID, never coordinates.

## Install

```sh
pnpm add @levdex/openui-geo maplibre-gl
```

`@levdex/openui-geo/core` has no OpenUI imports, so `@openuidev/react-lang` is not needed for this. You
need React 18, and the MapLibre GL stylesheet imported once:

```tsx
import "maplibre-gl/dist/maplibre-gl.css";
```

## A map with a layer and a legend

```tsx
import { GeoMap, GeoProvider, MapLegend, VectorLayer } from "@levdex/openui-geo/core";

export function WardMap() {
  return (
    <GeoProvider endpoint="https://geo.example.com" token={token}>
      <GeoMap center={[36.82, -1.29]} zoom={10} height={480}>
        <VectorLayer
          id="wards"
          dataset="ds_nairobi_wards"
          colorBy="registrations"
          scale="sequential"
          breaks={[0, 50, 100, 200, 400]}
          label="ward_name"
        />
        <MapLegend title="Registrations" layer="wards" />
      </GeoMap>
    </GeoProvider>
  );
}
```

`GeoProvider` takes `endpoint` and either `token` or `getToken`, a function that returns a token (or a promise of
one) each time a request is made. Use `getToken` when tokens expire.

`MapLegend` refers to a layer by its `id`. The other layers (`PointLayer`, `HexLayer`, `RasterLayer`,
`ChangeLayer`, `UncertaintyLayer`) and the controls (`LayerControl`, `TimeSlider`, `ScenarioControl`,
`ScenarioCompare`) are used the same way, as children of `GeoMap`. Controls never call a model.

## Read data yourself

The client and hooks that the components use are exported too:

```tsx
import { createGeoClient, useQuery } from "@levdex/openui-geo/core";

const client = createGeoClient({ endpoint: "https://geo.example.com", token });
```

`useQuery` and the other hooks (`useDataset`, `useRows`, `useTileJson`) run inside `GeoProvider`. Queries go
through geo-server's guarded, read-only SQL path, the same one the model's `run_sql` tool uses: SELECT only,
with a row limit and a timeout.

## Keep the model out of coordinates

A map you build by hand still gets its data from registered datasets. Register a file once
([step 2 of Getting started](integration.md#2-give-it-a-file)), keep the dataset ID, and pass the ID to the layer. If you
later let a model write maps, it uses the same IDs, so nothing changes in your data.

## Next

- [Components](components.md) for every prop.
- [Use with OpenUI](use-with-openui.md) to let a model compose the same components.
