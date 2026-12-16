import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import * as maplibregl from "maplibre-gl";
import { MapboxOverlay } from "@deck.gl/mapbox";
import { resolveBasemap } from "./basemaps";
import { GeoMapContext, LayerRegistry } from "./layer-registry";

export interface GeoMapProps {
  /** `[longitude, latitude]` of the view centre. */
  center?: [number, number];
  zoom?: number;
  /** A named free style (`light`, `dark`, `streets`, `minimal`) or, for hosts, a style URL. */
  basemap?: string;
  /** Card height in pixels. */
  height?: number;
  children?: ReactNode;
}

const card: CSSProperties = {
  position: "relative",
  background: "#fff",
  border: "1px solid #e5e7eb",
  borderRadius: 12,
  overflow: "hidden",
};
const zoomStack: CSSProperties = {
  position: "absolute",
  left: 16,
  top: 16,
  display: "flex",
  flexDirection: "column",
  gap: 0,
  zIndex: 1,
};
const zoomButton: CSSProperties = {
  width: 36,
  height: 36,
  background: "#fff",
  border: "1px solid #e5e7eb",
  cursor: "pointer",
  fontSize: 18,
  lineHeight: 1,
  padding: 0,
};

export function GeoMap({
  center = [0, 20],
  zoom = 2,
  basemap = "light",
  height = 420,
  children,
}: GeoMapProps) {
  const container = useRef<HTMLDivElement>(null);
  const [map, setMap] = useState<maplibregl.Map | null>(null);
  const overlayRef = useRef<MapboxOverlay | null>(null);
  const registry = useMemo(() => new LayerRegistry(), []);
  const initial = useRef({ center, zoom, style: resolveBasemap(basemap) });
  const style = resolveBasemap(basemap);

  // Create the map once; remove it on cleanup so StrictMode's second mount starts clean.
  useEffect(() => {
    if (!container.current) return;
    const m = new maplibregl.Map({
      container: container.current,
      style: initial.current.style,
      center: initial.current.center,
      zoom: initial.current.zoom,
      attributionControl: { compact: true },
    });
    const overlay = new MapboxOverlay({ interleaved: true, layers: [] });
    m.addControl(overlay as unknown as maplibregl.IControl);
    overlayRef.current = overlay;
    setMap(m);
    return () => {
      overlayRef.current = null;
      setMap(null);
      m.remove();
    };
  }, []);

  const firstView = useRef(true);
  useEffect(() => {
    if (!map) return;
    if (firstView.current) {
      firstView.current = false;
      return;
    }
    map.jumpTo({ center, zoom });
  }, [map, center[0], center[1], zoom]);

  const appliedStyle = useRef(initial.current.style);
  useEffect(() => {
    if (!map || style === appliedStyle.current) return;
    appliedStyle.current = style;
    map.setStyle(style);
  }, [map, style]);

  // Push the shared stack to MapLibre and deck.
  useEffect(() => {
    if (!map) return;
    const apply = () => {
      const deckLayers: unknown[] = [];
      for (const item of registry.stack()) {
        const made = registry.create(item.id, item.beforeId);
        if (item.kind === "deck") {
          deckLayers.push(made);
        } else if (made) {
          if (map.getLayer(item.id)) map.removeLayer(item.id);
          map.addLayer(
            made as maplibregl.LayerSpecification,
            item.beforeId && map.getLayer(item.beforeId) ? item.beforeId : undefined,
          );
        }
      }
      overlayRef.current?.setProps({ layers: deckLayers as never[] });
    };
    apply();
    return registry.subscribe(apply);
  }, [map, registry]);

  const ctx = useMemo(() => ({ registry, map }), [registry, map]);

  return (
    <div style={{ ...card, height }}>
      <div ref={container} style={{ position: "absolute", inset: 0 }} />
      <div style={zoomStack}>
        <button
          type="button"
          aria-label="Zoom in"
          style={{ ...zoomButton, borderRadius: "8px 8px 0 0" }}
          onClick={() => map?.zoomIn()}
        >
          +
        </button>
        <button
          type="button"
          aria-label="Zoom out"
          style={{ ...zoomButton, borderRadius: "0 0 8px 8px", borderTop: 0 }}
          onClick={() => map?.zoomOut()}
        >
          −
        </button>
      </div>
      <GeoMapContext.Provider value={ctx}>{children}</GeoMapContext.Provider>
    </div>
  );
}
