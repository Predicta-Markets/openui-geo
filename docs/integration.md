# Get your first map on screen

Start geo-server, give it a file and draw that file in a React app. It takes about ten minutes, and you
can paste every command. You don't need a model for this.

![The map you will have at the end: Kenya's counties, coloured by people per square kilometre, with a legend.](design/examples/getting-started-map.png)

You need [Docker](https://docs.docker.com/get-started/get-docker/) and [Node.js](https://nodejs.org/) 22.12 or newer.

## 1. Start geo-server

Download the compose file and start it. It runs geo-server, a PostGIS database for its registry, and an S3
store for the files you upload:

```sh
mkdir geo && cd geo
curl -O https://openuigeo.levdex.io/quickstart/compose.yml
docker compose up -d
```

Check that it is ready:

```sh
curl http://localhost:8080/health
```

```json
{"status":"ok","raster":"up"}
```

Give it a few seconds if the connection is refused. The compose file is for your own machine: its token is
`demo-token`, and everyone can read it here.

## 2. Give it a file

Download the sample, Kenya's 47 counties with their population density, and upload it:

```sh
curl -O https://openuigeo.levdex.io/quickstart/kenya-counties.geojson
curl http://localhost:8080/v1/datasets \
  -H "Authorization: Bearer demo-token" \
  -F kind=vector -F file=@kenya-counties.geojson
```

The answer has the dataset's ID and a brief, one line that tells a model what is in the file:

```json
{
  "id": "ds_551f20214c04452382e2c240f8237420",
  "kind": "vector",
  "brief": "kenya-counties.geojson (vector); 47 rows; ..."
}
```

Copy your `id`. It is all that a map, or a model, needs to use this file.

**Using your own file?** Each area needs a `pcode` column with a code that is unique to it.
[Vector and raster maps](vector-and-raster-maps.md) covers GeoParquet, points and GeoTIFFs.

## 3. Draw it

Create a React app and add the package. It needs React 18, and new Vite apps start with React 19, so the
second command also sets the version:

```sh
npm create vite@latest my-map -- --template react-ts --no-interactive
cd my-map
npm install react@18 react-dom@18 @types/react@18 @types/react-dom@18 \
  @levdex/openui-geo @openuidev/react-lang@1.3.0 maplibre-gl@6 zod@4
```

Replace `src/App.tsx` with this, and put your ID in place of `ds_your_id`:

<!-- snippet: examples/host-app/src/integration/quickstart.tsx -->
```tsx
import { Renderer } from "@openuidev/react-lang";
import { GeoProvider } from "@levdex/openui-geo/core";
import { geoLibrary } from "@levdex/openui-geo/openui";
import { setWorkerUrl } from "maplibre-gl";
import workerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?url";
import "maplibre-gl/dist/maplibre-gl.css";

setWorkerUrl(workerUrl); // Vite needs to be told where MapLibre's worker is.

const library = geoLibrary();

// Later, your model writes this. For now, put your dataset ID in place of ds_your_id.
const answer = `
counties = VectorLayer("counties", "ds_your_id", "density", "sequential",
  [0, 50, 150, 400, 1000, 6000])
legend = MapLegend("People per km²", "counties")
root = GeoMap([37.9, 0.4], 4.4, "light", [counties, legend])
`;

export default function App() {
  return (
    <GeoProvider endpoint="http://localhost:8080" token="demo-token">
      <Renderer response={answer} library={library} />
    </GeoProvider>
  );
}
```
<!-- /snippet -->

In `src/main.tsx`, delete the line `import './index.css'`. It holds the template's own styles. Then start the app:

```sh
npm run dev
```

Open <http://localhost:5173>. Your map is there, over a basemap with place names, and you can pan and zoom it.

The text in `answer` is OpenUI Lang. Change the legend's title, the class boundaries or the zoom, and save
to see the map follow. [Components](components.md) lists everything you can draw.

## 4. Let your model write it

In a real app the model writes `answer`. geo-server gives it what it needs:

- **A prompt** that teaches it the map components.
- **Tools** to find datasets and query them with read-only SQL.

You can call a tool yourself, to see what the model sees. Use your own ID again:

```sh
curl http://localhost:8080/v1/llm/tools/run_sql \
  -H "Authorization: Bearer demo-token" -H "Content-Type: application/json" \
  -d '{"sql": "SELECT county, density FROM ds_your_id ORDER BY density DESC LIMIT 3"}'
```

```json
{
  "columns": ["county", "density"],
  "rows": [
    { "county": "Nairobi", "density": 5817.8 },
    { "county": "Mombasa", "density": 3986.5 },
    { "county": "Vihiga", "density": 1108.5 }
  ]
}
```

Then pick the guide that fits your app. Each has the full code:

| You have | Read |
| --- | --- |
| An app that calls Claude, vLLM or another OpenAI-compatible model | [Use with agents](use-with-agents.md) |
| An app that already uses OpenUI | [Use with OpenUI](use-with-openui.md) |
| A React app, and no model | [Use in your app](use-in-your-app.md) |

## If something goes wrong

| What you see | What to do |
| --- | --- |
| `401` from geo-server | Send `demo-token`, without the `demo=` in front of it in the compose file. |
| `503` when you upload | geo-server has no storage for uploads. Set `GEO_S3_BUCKET` and its keys, as the compose file does. |
| An empty map, and a CORS error in the browser console | Your app is not on `http://localhost:5173`. Put its address in `GEO_CORS_ORIGINS` and run `docker compose up -d` again. |
| "The tiles have no column pcode" | Add a `pcode` column to your file, with a code that is unique to each area. |
| "Worker failed to load" | Keep the `setWorkerUrl` line from step 3. |
| A red card that names a prop | The answer broke that component's rules. They are in [components](components.md). |

## Before you go live

- **Use your own secrets and services.** Set a random `GEO_SERVER_TOKEN` and `GEO_TILE_SIGNING_SECRET`, and point geo-server
  at your own PostGIS and S3 bucket. [Server settings](../server/README.md#settings) lists every variable.
- **Keep the token off the browser.** Here the browser holds it. In production, put your backend in front of
  geo-server, as [Levdex does](use-with-openui.md#keep-the-token-on-your-server).
- **Decide how long files live.** Datasets can expire. [Storage](storage.md) explains the time to live, pinning, and
  registering files that you already host.

To stop everything and delete the sample data, run `docker compose down -v` in the `geo` folder.

The sample's boundaries are from [geoBoundaries](https://www.geoboundaries.org/), and its population is from
[WorldPop](https://www.worldpop.org/) 2020 (CC BY 4.0).
