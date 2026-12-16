# @predicta-markets/openui-geo

Map components for OpenUI, backed by geo-server.

## Add the components to your OpenUI library

```ts
import { createLibrary } from "@openuidev/react-lang";
import { geoComponents, geoLibrary } from "@predicta-markets/openui-geo";

// One call that merges your components with the geo ones:
export const library = geoLibrary({ components: hostComponents });

// Or by hand (OpenUI 1.3.0 takes an object, not an array):
export const same = createLibrary({ components: [...hostComponents, ...geoComponents], root: "GeoMap" });

// Or extend a library you already have:
export const extended = hostLibrary.extend({ components: { add: geoComponents } });
```

Import the MapLibre stylesheet once in your app: `import "maplibre-gl/dist/maplibre-gl.css";`

## GeoMap

`GeoMap(center, zoom, basemap, children)` holds layers and controls only. A table or chart
inside a map is refused with a readable message. A map holds at most 8 layers; controls are not
counted. The cap cannot be expressed in JSON Schema, so `contract/components.schema.json` does
not show it: it is stated in the component description and enforced when the map renders.

`basemap` is one of `light`, `dark`, `streets`, `minimal`. Hosts using the core `GeoMap` directly
may also pass a style URL.

## Contract

`pnpm schema:gen` writes `contract/components.schema.json`; `pnpm schema:check` fails when it is
out of date. Changing it needs a changeset: adding a component or child is minor, removing or
renaming one is major.
