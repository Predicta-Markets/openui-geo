import * as maplibregl from "maplibre-gl";
import "maplibre-gl/dist/maplibre-gl.css";
import { useEffect, useRef, useState } from "react";

// QA view for vector tiles (OUG-10). The package has no vector layer yet, so this page uses
// MapLibre directly: it fetches the TileJSON with the token and draws the signed tile URLs.
// Open it as ?view=tiles&endpoint=http://localhost:8080&dataset=ds_wards&token=...

export function TileView() {
  const params = new URLSearchParams(location.search);
  const endpoint = params.get("endpoint") ?? "";
  const dataset = params.get("dataset") ?? "";
  const token = params.get("token") ?? "";
  const box = useRef<HTMLDivElement>(null);
  const [status, setStatus] = useState("Loading tiles");

  useEffect(() => {
    let map: maplibregl.Map | undefined;
    let cancelled = false;
    (async () => {
      const res = await fetch(`${endpoint}/v1/tiles/${encodeURIComponent(dataset)}.json`, {
        headers: { authorization: `Bearer ${token}` },
      });
      if (!res.ok) {
        setStatus(`Could not load tiles (${res.status})`);
        return;
      }
      const tj = await res.json();
      if (cancelled || !box.current) return;
      const layer = tj.vector_layers?.[0]?.id as string;
      const [w, s, e, n] = tj.bounds as [number, number, number, number];
      map = new maplibregl.Map({
        container: box.current,
        style: { version: 8, sources: {}, layers: [{ id: "bg", type: "background", paint: { "background-color": "#f4f4f2" } }] },
        bounds: [w, s, e, n],
        fitBoundsOptions: { padding: 24 },
      });
      map.on("load", () => {
        map!.addSource("tiles", { type: "vector", tiles: tj.tiles, minzoom: tj.minzoom, maxzoom: tj.maxzoom, bounds: tj.bounds });
        map!.addLayer({ id: "fill", type: "fill", source: "tiles", "source-layer": layer, paint: { "fill-color": "#4c78a8", "fill-opacity": 0.5 } });
        map!.addLayer({ id: "line", type: "line", source: "tiles", "source-layer": layer, paint: { "line-color": "#1f3b5c", "line-width": 1 } });
        setStatus("");
      });
    })().catch((err) => setStatus(`Could not load tiles: ${String(err)}`));
    return () => {
      cancelled = true;
      map?.remove();
    };
  }, [endpoint, dataset, token]);

  return (
    <div style={{ maxWidth: 720, margin: "24px auto", fontFamily: "system-ui, sans-serif" }}>
      <div ref={box} style={{ height: 420 }} />
      {status && <p role="status">{status}</p>}
    </div>
  );
}
