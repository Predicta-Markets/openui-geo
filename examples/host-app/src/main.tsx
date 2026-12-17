import { createRoot } from "react-dom/client";
import { TileView } from "./TileView";
import { GeoMap, GeoProvider, useLayerData, useRegisterLayer } from "@predicta-markets/openui-geo/core";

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
