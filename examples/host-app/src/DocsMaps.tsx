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

/** A comma-separated list of numbers from a query parameter, or the fallback. */
function numbers(raw: string | null, fallback: number[]): number[] {
  if (!raw) return fallback;
  const parsed = raw.split(",").map(Number);
  return parsed.every(Number.isFinite) ? parsed : fallback;
}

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
        {map === "choropleth" && (
          // Any area dataset coloured by one column. `centre` is "lng,lat"; `breaks` a comma list.
          <GeoMap center={numbers(q.get("centre"), [37.9, 0.2]) as [number, number]} zoom={Number(q.get("zoom") ?? 5)} height={Number(q.get("height") ?? 520)} basemap={BLANK}>
            <VectorLayer
              id="areas"
              dataset={q.get("vector") ?? ""}
              colorBy={q.get("colorBy") ?? "value"}
              scale="sequential"
              breaks={numbers(q.get("breaks"), [])}
              label={q.get("label") ?? undefined}
            />
            <MapLegend title={q.get("title") ?? ""} layer="areas" units={q.get("units") ?? undefined} />
          </GeoMap>
        )}
        {map === "grid" && (
          // Any raster dataset with a named colormap and a fixed range.
          <GeoMap center={numbers(q.get("centre"), [37.9, 0.2]) as [number, number]} zoom={Number(q.get("zoom") ?? 5)} height={Number(q.get("height") ?? 520)} basemap={BLANK}>
            <RasterLayer
              id="grid"
              dataset={q.get("raster") ?? ""}
              colormap={(q.get("colormap") ?? "viridis") as "blues" | "viridis" | "rdbu" | "openui"}
              range={numbers(q.get("range"), [0, 100]) as [number, number]}
              units={q.get("units") ?? undefined}
            />
            <MapLegend title={q.get("title") ?? ""} layer="grid" units={q.get("units") ?? undefined} />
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
