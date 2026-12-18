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

## FeatureTable

`FeatureTable(dataset, query, columns, sortBy, limit, idField)` shows numbers behind a map as a plain
accessible table. Give a `dataset` (geo-server reads its declared columns, sorted and limited),
a `query` (SQL as written, read-only; the query does its own ORDER BY and LIMIT), or both: a
`dataset` with a `query` links the rows to that dataset, and the query is what is shown.

- `columns`: `name`, `label?`, `format` (`text`, `number`, `percent`, `signed percent`, `range`),
  `highField?` (for `range`: the column with the high end; it is not shown on its own), and
  `projected?` (a dashed header and a "Projected" tag). A percent format reads a fraction: 0.41
  shows as 41%.
- `sortBy?` sorts descending and must name a listed column. `limit?` is 1 to 100, default 10.
- `idField?` names the feature id column. A query defaults to `feature_id`, then `id`. A dataset
  needs `idField` set to link its rows. Without a usable id the rows still show, unlinked, with a
  note.

### Linking rows and features

Wrap each answer's Renderer in `GeoAnswer`, exported from `@predicta-markets/openui-geo/core`:

```tsx
import { GeoAnswer, GeoProvider } from "@predicta-markets/openui-geo/core";

<GeoProvider endpoint={endpoint} getToken={getToken}>
  <GeoAnswer>
    <Renderer response={answer} library={library} onAction={onAction} />
  </GeoAnswer>
</GeoProvider>;
```

Hovering a row highlights its feature on any layer of the same dataset in the same answer, and
hovering a feature highlights its row. Two answers never link to each other. Without `GeoAnswer`
a component highlights only itself, and clicks still send `geo.select`.

### The `geo.select` action

A click on a map feature sends an OpenUI action. A layer gets the sender from
`useGeoSelectAction()` and passes it to `useFeatureInteraction(dataset, onSelect)`:

```ts
const { select } = useFeatureInteraction(dataset, useGeoSelectAction());
select(featureId); // or select(featureId, { period, scenario })
```

The host receives:

- `event.type === "geo.select"`
- `event.params`: `{ dataset, feature_id, period?, scenario? }`. `period` and `scenario` are
  absent until TimeSlider and ScenarioCompare exist.
- `event.humanFriendlyMessage`: `Selected <feature_id>`. A host can forward it to its agent as the
  user's message.

The fields sit under `params` because react-lang rebuilds the action with only `type` and `params`.
`geo.retry` is unchanged.

## Contract

`pnpm schema:gen` writes `contract/components.schema.json`; `pnpm schema:check` fails when it is
out of date. Changing it needs a changeset: adding a component or child is minor, removing or
renaming one is major.
