import { createRoot } from "react-dom/client";
import { TileView } from "./TileView";
import { DocsMaps } from "./DocsMaps";
import { EvalRender } from "./eval/EvalRender";
import {
  ChangeLayer,
  ContractVersionNotice,
  FeatureTable,
  GeoAnswer,
  GeoMap,
  GeoProvider,
  LayerControl,
  MapLegend,
  PointLayer,
  RasterLayer,
  UncertaintyLayer,
  VectorLayer,
  useFeatureInteraction,
  useLayerData,
  useRegisterLayer,
  type GeoSelectParams,
} from "@levdex/openui-geo/core";
// Recorded Arrow responses from testdata/ (the shape /v1/query returns). Served to the points view below.
import stagesArrow from "../../../testdata/stages_sample.arrow?url";
import stagesWhereArrow from "../../../testdata/stages_sample_where_registrations_gt_100.arrow?url";
// The projection's canned answers (OUG-27): the periods and the 2024 and 2030 baseline areas.
import projectionPeriodsArrow from "../../../testdata/projection_periods_sample.arrow?url";
import projectionAreasArrow from "../../../testdata/projection_wards_2024_2030_sample.arrow?url";
// The 2030 low and high bounds of every ward, in the range query's shape (UncertaintyLayer).
import projectionRangesArrow from "../../../testdata/projection_wards_2030_range_sample.arrow?url";
// Synthetic TileJSON from testdata/tilejson/, served to the raster and change views below (the tiles themselves are not served).
import rainfallTileJson from "../../../testdata/tilejson/rainfall.json?url";
import wardsTileJson from "../../../testdata/tilejson/wards_change.json?url";

// Minimal QA views for the loading and error states (OUG-11), and the FeatureTable answer (OUG-22).
// The full canned fixtures are OUG-14. The layers below are local to this host app; they are not
// public components.

const json = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

// Recorded `POST /v1/query` JSON response for the top-5 ward query. Valid rows only, the same rows
// as testdata/rows/ward_top5_rows.json.
const TOP5_ROWS = [
  { feature_id: "ward-embakasi-north", ward_name: "Embakasi North", observed_2024: 3120, projected_2030: 4410, change: 0.41, low: 3900, high: 4950 },
  { feature_id: "ward-makadara", ward_name: "Makadara", observed_2024: 2480, projected_2030: 3140, change: 0.27, low: 2950, high: 3330 },
  { feature_id: "ward-embakasi-east", ward_name: "Embakasi East", observed_2024: 2910, projected_2030: 3620, change: 0.24, low: 3380, high: 3860 },
  { feature_id: "ward-south-b", ward_name: "South B", observed_2024: 1760, projected_2030: 2170, change: 0.23, low: 2040, high: 2300 },
  { feature_id: "ward-langata", ward_name: "Lang'ata", observed_2024: 1540, projected_2030: 1800, change: 0.17, low: 1700, high: 1890 },
];

const mockFetch: typeof fetch = async (input) => {
  const url = String(input);
  if (url.includes("/v1/query")) return json(200, { rows: TOP5_ROWS });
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
  if (url.endsWith("/v1/tiles/ds_wards.json")) return tileJsonFile(wardsTileJson);
  if (!url.endsWith("/v1/query")) return mockFetch(input, init);
  const sql = String((JSON.parse(String(init?.body ?? "{}")) as { sql?: string }).sql ?? "");
  const file = sql.includes("SELECT period, is_projected")
    ? projectionPeriodsArrow
    : sql.includes("AS low")
      ? projectionRangesArrow
      : projectionAreasArrow;
  const bytes = await (await fetch(file)).arrayBuffer();
  return new Response(bytes, { headers: { "content-type": "application/vnd.apache.arrow.stream" } });
};

const neverFetch: typeof fetch = () => new Promise<Response>(() => {});

/**
 * The version-mismatch scene: /v1/version answers a contract this package does not expect. Its own
 * fetch. The shared mockFetch answers /v1/version with a 404, and a failed check is silent, so
 * every other scene shows no notice.
 */
const versionMismatchFetch: typeof fetch = async (input, init) => {
  if (String(input).endsWith("/v1/version")) {
    return json(200, { version: "9.0.0", git_sha: "qa", contract_version: "9.0" });
  }
  return mockFetch(input, init);
};

/** A TileJSON file from testdata/, as a response. */
const tileJsonFile = async (file: string) =>
  new Response(await (await fetch(file)).text(), { headers: { "content-type": "application/json" } });

/** The two levels of the levels view (OUG-32): the counties and the wards, and the wards' values. */
const LEVEL_COUNTIES = "bnd_ke_adm2_2022";
const LEVEL_WARDS = "bnd_ke_adm3_2022";
const WARD_POP_ROWS = Array.from({ length: 12 }, (_, i) => ({ pcode: `KE047${String(i + 1).padStart(3, "0")}`, pop: 1000 + 100 * (i + 1) }));

/**
 * Answers the levels view: the catalog with the zoom windows and titles, the wards' values, the
 * county roll-up and the TileJSON of both levels. The tiles themselves are not served (as the other views).
 */
const levelsFetch: typeof fetch = async (input, init) => {
  const url = String(input);
  const method = init?.method ?? "GET";
  if (url.endsWith("/v1/boundaries") && method === "GET") {
    return json(200, {
      boundaries: [
        { id: LEVEL_COUNTIES, brief: "", min_zoom: 0, max_zoom: 12, code_field: "pcode", name_field: "county_name", parent: null, vintage: "2022", level_title: "Counties" },
        { id: LEVEL_WARDS, brief: "", min_zoom: 8, max_zoom: 12, code_field: "pcode", name_field: "ward_name", parent: LEVEL_COUNTIES, vintage: "2022", level_title: "Wards" },
      ],
    });
  }
  if (url.endsWith("/v1/datasets/ds_wards_values")) {
    return json(200, { id: "ds_wards_values", name: "Population", kind: "table", geometry_ref: { boundary: LEVEL_WARDS, join_key: "pcode" } });
  }
  if (url.endsWith(`/v1/tiles/${LEVEL_COUNTIES}.json`) || url.endsWith(`/v1/tiles/${LEVEL_WARDS}.json`)) {
    return tileJsonFile(wardsTileJson);
  }
  if (url.endsWith(`/v1/boundaries/${LEVEL_COUNTIES}/rollup`) && method === "POST") {
    return json(201, { dataset_id: "ds_rolled_counties", row_count: 2, expires_at: "2030-01-01T00:00:00Z", label: "Rolled up", method: "parent_sum", from: LEVEL_WARDS, to: LEVEL_COUNTIES });
  }
  if (url.endsWith("/v1/query")) {
    const sql = String((JSON.parse(String(init?.body ?? "{}")) as { sql?: string }).sql ?? "");
    if (sql.includes("ds_rolled_counties")) return json(200, { rows: [{ pcode: "KE047A", pop: 9300 }, { pcode: "KE047B", pop: 10500 }] });
    return json(200, { rows: WARD_POP_ROWS });
  }
  return mockFetch(input, init);
};

/** Answers the raster view: a raster dataset and a vector boundary dataset, with their TileJSON. */
const rasterFetch: typeof fetch = async (input, init) => {
  const url = String(input);
  if (url.endsWith("/v1/datasets/ds_rainfall")) return json(200, { id: "ds_rainfall", name: "Rainfall", kind: "raster" });
  if (url.endsWith("/v1/datasets/ds_wards")) return json(200, { id: "ds_wards", name: "Wards", kind: "vector" });
  if (url.includes("/v1/tiles/ds_rainfall.json")) return tileJsonFile(rainfallTileJson);
  if (url.includes("/v1/tiles/ds_wards.json")) return tileJsonFile(wardsTileJson);
  return mockFetch(input, init);
};

function TestLayer({ id, dataset, component }: { id: string; dataset: string; component: string }) {
  useLayerData(id, component, dataset);
  useRegisterLayer({ id, kind: "deck", create: () => null });
  return null;
}

/** A stand-in for a feature layer on ds_wards: one button per feature, linked through GeoAnswer. */
function WardFeatures() {
  const { hoveredId, setHovered, select } = useFeatureInteraction("ds_wards", (params: GeoSelectParams) =>
    console.log("geo.select", params),
  );
  return (
    <ul style={{ display: "flex", gap: 8, listStyle: "none", padding: 0, margin: "12px 0", flexWrap: "wrap" }}>
      {TOP5_ROWS.map((r) => (
        <li key={r.feature_id}>
          <button
            type="button"
            data-feature-id={r.feature_id}
            onMouseEnter={() => setHovered(r.feature_id)}
            onMouseLeave={() => setHovered(null)}
            onFocus={() => setHovered(r.feature_id)}
            onBlur={() => setHovered(null)}
            onClick={() => select(r.feature_id)}
            style={{
              padding: "6px 10px",
              borderRadius: 8,
              border: "1px solid #d1d5db",
              background: hoveredId === r.feature_id ? "#eef2ff" : "#fff",
            }}
          >
            {r.ward_name}
          </button>
        </li>
      ))}
    </ul>
  );
}

function App() {
  const params = new URLSearchParams(location.search);
  const state = params.get("state") ?? "error";
  const view = params.get("view");
  if (view === "tiles") return <TileView />;
  if (view === "docs") return <DocsMaps />;

  const loading = state === "loading";
  if (state === "uncertainty") {
    return (
      <div style={{ maxWidth: 880, margin: "24px auto", fontFamily: "system-ui, sans-serif" }}>
        <GeoProvider endpoint="http://geo.test" fetch={changeFetch}>
          <GeoMap basemap="minimal" height={420}>
            <ChangeLayer id="change" dataset="proj_wards_2030" baselinePeriod={2024} period={2030} measure="percent" />
            <UncertaintyLayer id="uncertainty" dataset="proj_wards_2030" period={2030} style="hatch" />
            <MapLegend title="Change in registrations, 2024 to 2030" layer="change" units="%" />
            <LayerControl />
          </GeoMap>
        </GeoProvider>
      </div>
    );
  }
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

  if (view === "version-mismatch") {
    return (
      <div style={{ maxWidth: 720, margin: "24px auto", fontFamily: "system-ui, sans-serif" }}>
        <GeoProvider endpoint="http://geo.test" fetch={versionMismatchFetch}>
          <ContractVersionNotice />
          <GeoMap basemap="minimal" height={420}>
            <TestLayer id="a" component="VectorLayer" dataset="ok" />
          </GeoMap>
        </GeoProvider>
      </div>
    );
  }

  if (view === "table") {
    return (
      <div style={{ maxWidth: 720, margin: "24px auto", fontFamily: "system-ui, sans-serif" }}>
        <GeoProvider endpoint="http://geo.test" fetch={mockFetch}>
          {/* One answer: the map, the features and the table link to each other through GeoAnswer. */}
          <GeoAnswer>
            <GeoMap basemap="minimal" height={260}>
              <TestLayer id="wards" component="VectorLayer" dataset="ok" />
            </GeoMap>
            <WardFeatures />
            <FeatureTable
              query="SELECT feature_id, ward_name, observed_2024, projected_2030, change, low, high FROM ds_wards ORDER BY change DESC LIMIT 5"
              linkDataset="ds_wards"
              sortBy="change"
              limit={5}
              columns={[
                { name: "ward_name", label: "Ward" },
                { name: "observed_2024", label: "2024 observed", format: "number" },
                { name: "projected_2030", label: "2030 projected", format: "number", projected: true },
                { name: "change", label: "Change", format: "signed percent" },
                { name: "low", label: "Low – high range", format: "range", highField: "high" },
                { name: "high" },
              ]}
            />
          </GeoAnswer>
        </GeoProvider>
      </div>
    );
  }

  if (state === "raster") {
    return (
      <div style={{ maxWidth: 720, margin: "24px auto", fontFamily: "system-ui, sans-serif" }}>
        <GeoProvider endpoint="http://geo.test" fetch={rasterFetch}>
          <GeoMap basemap="minimal" height={420}>
            {/* The raster is written first, so the boundary layer draws above it. */}
            <RasterLayer id="rain" dataset="ds_rainfall" colormap="blues" range={[0, 100]} units="mm" />
            <VectorLayer id="wards" dataset="ds_wards" colorBy="change_pct" scale="diverging" breaks={[-5, 0, 10]} />
            <MapLegend title="Rainfall" layer="rain" />
          </GeoMap>
        </GeoProvider>
      </div>
    );
  }

  if (view === "levels") {
    return (
      <div style={{ maxWidth: 720, margin: "24px auto", fontFamily: "system-ui, sans-serif" }}>
        <GeoProvider endpoint="http://geo.test" fetch={levelsFetch}>
          {/* Counties from zoom 0, wards from zoom 8: zoom in and the level, the labels and the legend title change. */}
          <GeoMap basemap="minimal" height={420}>
            <VectorLayer id="pop" dataset="ds_wards_values" levels={[LEVEL_COUNTIES, LEVEL_WARDS]} colorBy="pop" scale="sequential" breaks={[0, 5000, 10000, 12000]} />
            <MapLegend title="Population" layer="pop" />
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

// `/eval/` draws one evaluation answer (see src/eval/EvalRender.tsx); every other path is the QA app.
const Page = window.location.pathname.startsWith("/eval") ? EvalRender : App;
createRoot(document.getElementById("root")!).render(<Page />);
