import { setWorkerUrl } from "maplibre-gl";
// MapLibre 6 loads its worker from a separate file; a production build does not emit it unless it is named.
import workerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?url";
import { GeoMap, GeoProvider, MapLegend, RasterLayer, VectorLayer } from "@levdex/openui-geo/core";

// Live views for the documentation screenshots (docs/vector-and-raster-maps.md). They read a real
// geo-server, not canned fixtures. Run one locally, register the files, then open
// `?view=docs&map=kenya|rain` with `endpoint`, `token` and the dataset IDs as query parameters.
// A plain background replaces the basemap, so a screenshot does not depend on a third-party tile server.
setWorkerUrl(new URL(workerUrl, location.href).href);
const BLANK = `${location.origin}/blank-style.json`;

export function DocsMaps() {
  const q = new URLSearchParams(location.search);
  const endpoint = q.get("endpoint") ?? "http://localhost:8080";
  const token = q.get("token") ?? "";
  const map = q.get("map") ?? "kenya";
  const frame = { width: 760, margin: "0 auto", fontFamily: "system-ui, sans-serif" } as const;
  return (
    <div style={frame} data-docs-map={map}>
      <GeoProvider endpoint={endpoint} token={token}>
        {map === "kenya" && (
          <GeoMap center={[37.9, 0.2]} zoom={4.9} height={520} basemap={BLANK}>
            <VectorLayer
              id="provinces"
              dataset={q.get("vector") ?? ""}
              colorBy="area_km2"
              scale="sequential"
              breaks={[0, 50000, 100000, 200000]}
              label="province"
            />
            <MapLegend title="Area of each province" layer="provinces" units="km²" />
          </GeoMap>
        )}
        {map === "rain" && (
          <GeoMap center={[36.8, -1.29]} zoom={10.2} height={460} basemap={BLANK}>
            <RasterLayer id="rain" dataset={q.get("raster") ?? ""} colormap="blues" range={[0, 100]} units="mm" />
            <MapLegend title="Rainfall (synthetic)" layer="rain" units="mm" />
          </GeoMap>
        )}
      </GeoProvider>
    </div>
  );
}
