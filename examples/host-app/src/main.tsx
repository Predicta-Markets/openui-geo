import { createRoot } from "react-dom/client";
import { TileView } from "./TileView";
import {
  ChangeLayer,
  GeoMap,
  GeoProvider,
  LayerControl,
  MapLegend,
  PointLayer,
  useLayerData,
  useRegisterLayer,
} from "@predicta-markets/openui-geo/core";
// Recorded Arrow responses from testdata/ (the shape /v1/query returns). Served to the points view below.
import stagesArrow from "../../../testdata/stages_sample.arrow?url";
import stagesWhereArrow from "../../../testdata/stages_sample_where_registrations_gt_100.arrow?url";
// The projection's canned answers (OUG-27): the periods and the 2024 and 2030 baseline areas, plus the boundary tiles' description.
import projectionPeriodsArrow from "../../../testdata/projection_periods_sample.arrow?url";
import projectionAreasArrow from "../../../testdata/projection_wards_2024_2030_sample.arrow?url";
import wardsTileJson from "../../../testdata/tilejson/wards_change.json";

// Minimal QA views for the loading and error states (OUG-11). The full canned fixtures are OUG-14.
// The layers below are local to this host app; they are not public components.

const json = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

const mockFetch: typeof fetch = async (input) => {
  const url = String(input);
  if (url.includes("/datasets/ok")) return json(200, { id: "ok", name: "Sample", kind: "vector" });
  if (url.includes("/datasets/")) {
    return json(404, { error: { code: "dataset_not_found", message: "Dataset not found: missing-ds" } });
  }
  return json(404, { error: { code: "not_found", message: "Not found" } });
};

/** Answers /v1/query from the recorded fixtures: a dataset read, or the WHERE subset. */
const pointsFetch: typeof fetch = async (input, init) => {
  if (!String(input).endsWith("/v1/query")) return mockFetch(input, init);
  const sql = String((JSON.parse(String(init?.body ?? "{}")) as { sql?: string }).sql ?? "");
  const file = sql.includes("registrations > 100") ? stagesWhereArrow : stagesArrow;
  const bytes = await (await fetch(file)).arrayBuffer();
  return new Response(bytes, { headers: { "content-type": "application/vnd.apache.arrow.stream" } });
};

/** Answers a projection's requests from the canned fixtures: its record, tiles, periods and areas. */
const changeFetch: typeof fetch = async (input, init) => {
  const url = String(input);
  if (url.endsWith("/v1/datasets/proj_wards_2030")) {
    return json(200, { id: "proj_wards_2030", name: "Wards 2030", kind: "projection", geometry_ref: "ds_wards" });
  }
  if (url.endsWith("/v1/tiles/ds_wards.json")) return json(200, wardsTileJson);
  if (!url.endsWith("/v1/query")) return mockFetch(input, init);
  const sql = String((JSON.parse(String(init?.body ?? "{}")) as { sql?: string }).sql ?? "");
  const file = sql.includes("SELECT period, is_projected") ? projectionPeriodsArrow : projectionAreasArrow;
  const bytes = await (await fetch(file)).arrayBuffer();
  return new Response(bytes, { headers: { "content-type": "application/vnd.apache.arrow.stream" } });
};

const neverFetch: typeof fetch = () => new Promise<Response>(() => {});

function TestLayer({ id, dataset, component }: { id: string; dataset: string; component: string }) {
  useLayerData(id, component, dataset);
  useRegisterLayer({ id, kind: "deck", create: () => null });
  return null;
}

function App() {
  if (new URLSearchParams(location.search).get("view") === "tiles") return <TileView />;
  const state = new URLSearchParams(location.search).get("state") ?? "error";
  const loading = state === "loading";
  if (state === "change") {
    return (
      <div style={{ maxWidth: 880, margin: "24px auto", fontFamily: "system-ui, sans-serif" }}>
        <GeoProvider endpoint="http://geo.test" fetch={changeFetch}>
          <GeoMap basemap="minimal" height={420}>
            <ChangeLayer id="change" dataset="proj_wards_2030" baselinePeriod={2024} period={2030} measure="percent" />
            <MapLegend title="Change in registrations, 2024 to 2030" layer="change" units="%" />
            <LayerControl />
          </GeoMap>
        </GeoProvider>
      </div>
    );
  }
  if (state === "points") {
    return (
      <div style={{ maxWidth: 720, margin: "24px auto", fontFamily: "system-ui, sans-serif" }}>
        <GeoProvider endpoint="http://geo.test" fetch={pointsFetch}>
          <GeoMap basemap="minimal" height={420}>
            <PointLayer
              id="stages"
              dataset="ds_stages_sample"
              radiusBy="registrations"
              colorBy="registrations"
              tooltip={["stage_id", "registrations"]}
            />
          </GeoMap>
          <div style={{ height: 16 }} />
          <GeoMap basemap="minimal" height={420}>
            <PointLayer
              id="busy"
              query="SELECT * FROM ds_stages_sample WHERE registrations > 100"
              radiusBy="registrations"
              tooltip={["stage_id", "registrations"]}
            />
          </GeoMap>
        </GeoProvider>
      </div>
    );
  }
  return (
    <div style={{ maxWidth: 720, margin: "24px auto", fontFamily: "system-ui, sans-serif" }}>
      <GeoProvider endpoint="http://geo.test" fetch={loading ? neverFetch : mockFetch}>
        <GeoMap basemap="minimal" height={420} onRetry={(info) => console.log("geo.retry", info)}>
          {loading ? (
            <TestLayer id="a" component="VectorLayer" dataset="ok" />
          ) : (
            <>
              <TestLayer id="a" component="VectorLayer" dataset="ok" />
              <TestLayer id="b" component="VectorLayer" dataset="missing-ds" />
            </>
          )}
        </GeoMap>
      </GeoProvider>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<App />);
