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
