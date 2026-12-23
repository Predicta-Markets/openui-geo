# Use with OpenUI

Add the geo components to an OpenUI app you already have. Your model keeps writing OpenUI Lang. It gains
`GeoMap`, the layers and the controls, and it names datasets by ID instead of writing coordinates.

This guide assumes geo-server is running and your files are registered
([steps 1 and 2 of Getting started](integration.md)).

## How the pieces fit

1. Your OpenUI library lists the components the model may use. You add the geo components to that list.
2. The system prompt for your model is built from the library. For the geo components, geo-server writes
   the prompt fragment, so the text always matches the contract version it serves.
3. The model answers in OpenUI Lang. `Renderer` turns that into React, and the geo components fetch their
   tiles and rows from geo-server themselves.

![Architecture](design/architecture.png)

## 1. Install

```sh
pnpm add @levdex/openui-geo @openuidev/react-lang@1.3.0 zod@^4
```

`@openuidev/react-lang` must be 1.3.0 exactly, because the components are registered against it. The
package needs React 18 and MapLibre GL's stylesheet (`import "maplibre-gl/dist/maplibre-gl.css"` once in
your app).

## 2. Add the components to your library

`geoLibrary` merges your own components with the geo ones and makes `GeoMap` the root:

```tsx
import { geoLibrary } from "@levdex/openui-geo/openui";
import { Stack, Metric } from "./components"; // your own defineComponent components

export const library = geoLibrary({ components: [Stack, Metric] });
```

If you build the library yourself, merge the `geoComponents` list instead. This is the same thing:

```tsx
import { createLibrary } from "@openuidev/react-lang";
import { geoComponents } from "@levdex/openui-geo/openui";

export const library = createLibrary({
  components: [Stack, Metric, ...geoComponents],
  root: "GeoMap",
});
```

Keep `root: "GeoMap"` when answers are maps. If your answers are a page that may contain maps, choose your own
root and let the model place `GeoMap` inside it.

To give the model only some components, filter the list by name before you build the library, and ask
geo-server for the prompt for the same names (next step).

## 3. Build the prompt

Your library produces the prompt for your own components. For the geo components, fetch the fragment from
geo-server and add it to the system prompt. The same component names always give the same text, so cache it:

```ts
import { getGeoPrompt } from "@levdex/openui-geo/core";

const geoPrompt = await getGeoPrompt(GEO_ENDPOINT, ["GeoMap", "VectorLayer", "MapLegend"], {
  token: GEO_TOKEN,
});
const system = [yourSystemPrompt, geoPrompt].join("\n\n");
```

The model also needs the geo tools, so it can list datasets, read their briefs and run SQL. See
[Use with agents](use-with-agents.md) for the tool loop and for Claude, OpenAI-compatible endpoints
and MCP.

The fragment for `GeoMap`, `VectorLayer` and `MapLegend` is about 350 tokens.

## 4. Render the answer

Wrap the renderer in `GeoProvider`, which tells the components where geo-server is:

```tsx
import { Renderer } from "@openuidev/react-lang";
import { ContractVersionNotice, GeoProvider } from "@levdex/openui-geo/core";
import { library } from "./library";

export function Answer({ response }: { response: string }) {
  return (
    <GeoProvider endpoint={GEO_ENDPOINT} token={GEO_TOKEN}>
      <ContractVersionNotice />
      <Renderer response={response} library={library} />
    </GeoProvider>
  );
}
```

`ContractVersionNotice` is optional. It shows a short notice when geo-server speaks a different contract
version than your package, for example after upgrading only one of them. See [Versioning](versioning.md).

The components call geo-server from the browser, so the browser needs a way to authenticate. Pass `token`
for a short-lived token, or `getToken` for a function that fetches one when a request is made. If the long-lived token
must stay on your server, put your own backend in front of geo-server and point `endpoint` at it
([how Levdex does it](#keep-the-token-on-your-server)).

## Keep the token on your server

Levdex, the first host, keeps the geo-server token on its API and never in the browser. Its API serves
geo-server at `/geo/{path}` and checks each request against the signed-in user's study before it forwards
it. The browser's `GeoProvider` calls that proxy with the session cookie and a study header, and no
`Authorization` header.

- **Token.** The host's token lives in the API's environment (`LEVDEX_GEO_TOKEN`, matching the `host=token`
  entry in `GEO_SERVER_TOKEN`). The browser never sees it.
- **Tile URLs.** Set `GEO_PUBLIC_URL` to the proxy's public address (in Levdex's compose file,
  `http://localhost:8000/geo`), so TileJSON points tile requests back through the proxy. Signed tile URLs
  (`exp`, `host`, `sig`) are passed through without a token, as the signature checks them.
- **Prompt and tools.** The API fetches `/v1/llm/prompt` and `/v1/llm/tools` from geo-server and wraps each
  tool with a `geo_` prefix, so a geo tool can't clash with a host tool of the same name.

## What the model writes

The model writes OpenUI Lang with dataset IDs and column names, never geometry:

```text
wards = VectorLayer("wards", "ds_nairobi_wards", "registrations", "sequential", [0, 50, 100, 200, 400])
legend = MapLegend("Registrations", "wards")
root = GeoMap([36.82, -1.29], 10, "light", [wards, legend])
```

The arguments are positional, in the order of each component's props. Every component, prop and limit is listed in
[Components](components.md), with an example for each.

## Next

- [Use in your app](use-in-your-app.md) to render the components without OpenUI.
- [Use with agents](use-with-agents.md) to give a model the geo tools.
- [LLM surface](llm-surface.md) for the routes behind the prompt and tools.
