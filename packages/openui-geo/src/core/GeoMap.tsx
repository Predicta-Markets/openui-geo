import {
  Children,
  Component,
  isValidElement,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
  type ReactNode,
} from "react";
import * as maplibregl from "maplibre-gl";
import { MapboxOverlay } from "@deck.gl/mapbox";
import { resolveBasemap } from "./basemaps";
import { LayerErrorCard, type RetryInfo } from "./LayerErrorCard";
import { MapLoading } from "./MapLoading";
import { GeoMapContext, LayerRegistry } from "./layer-registry";
import type { StackItem } from "./layer-stack";

/** Turns a thrown render error in one layer into that layer's error status. */
class LayerBoundary extends Component<
  { registry: LayerRegistry; id: string; name: string; children: ReactNode },
  { failed: boolean }
> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  componentDidCatch(error: Error) {
    this.props.registry.setStatus(this.props.id, {
      status: "error",
      component: this.props.name,
      error: { code: "invalid_props", message: error.message },
    });
  }
  render() {
    return this.state.failed ? null : this.props.children;
  }
}

/** What GeoMap drew for one MapLibre registration, so it can update or remove exactly that. */
interface Owned {
  version: string | undefined;
  /** The MapLibre layer this one is drawn under, or undefined for the top. */
  beforeId: string | undefined;
  layerIds: string[];
  sourceIds: string[];
}

interface Bundle {
  sources: Record<string, unknown>;
  layers: maplibregl.LayerSpecification[];
}

/** A registration may return a bundle, or one MapLibre layer spec (the original shape). */
function asBundle(made: unknown): Bundle {
  if (!made) return { sources: {}, layers: [] };
  const m = made as Partial<Bundle>;
  if (Array.isArray(m.layers)) return { sources: m.sources ?? {}, layers: m.layers };
  return { sources: {}, layers: [made as maplibregl.LayerSpecification] };
}

function removeOwned(map: maplibregl.Map, rec: Owned): void {
  for (const id of [...rec.layerIds].reverse()) if (map.getLayer(id)) map.removeLayer(id);
  for (const id of rec.sourceIds) if (map.getSource(id)) map.removeSource(id);
}

/**
 * The first drawn MapLibre layer above stack item `i`. Layers above that have no record or
 * no layers (in error, or still loading) are skipped.
 */
function layerAbove(stack: readonly StackItem[], i: number, records: Map<string, Owned>, map: maplibregl.Map): string | undefined {
  for (let j = i + 1; j < stack.length; j++) {
    const item = stack[j]!;
    if (item.kind !== "maplibre") continue;
    const first = records.get(item.id)?.layerIds[0];
    if (first && map.getLayer(first)) return first;
  }
  return undefined;
}

function childName(child: ReactNode): string {
  if (isValidElement(child) && typeof child.type !== "string") {
    const t = child.type as { displayName?: string; name?: string };
    return t.displayName ?? t.name ?? "Layer";
  }
  return "Layer";
}

export interface GeoMapProps {
  /** `[longitude, latitude]` of the view centre. */
  center?: [number, number];
  zoom?: number;
  /** A named free style (`light`, `dark`, `streets`, `minimal`) or, for hosts, a style URL. */
  basemap?: string;
  /** Card height in pixels. */
  height?: number;
  children?: ReactNode;
  /** Called when someone presses "Ask again" on a layer error card. */
  onRetry?: (info: RetryInfo) => void;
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
  onRetry,
}: GeoMapProps) {
  const container = useRef<HTMLDivElement>(null);
  const [map, setMap] = useState<maplibregl.Map | null>(null);
  const overlayRef = useRef<MapboxOverlay | null>(null);
  const registry = useMemo(() => new LayerRegistry(), []);
  const owned = useRef(new Map<string, Owned>());
  const statuses = useSyncExternalStore(registry.subscribe, registry.statuses);
  const [idle, setIdle] = useState(false);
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
    m.once("idle", () => setIdle(true));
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

  // setStyle removes every custom layer and source. They are drawn again once the new style loads.
  const appliedStyle = useRef(initial.current.style);
  const styleLoading = useRef(false);
  useEffect(() => {
    if (!map || style === appliedStyle.current) return;
    appliedStyle.current = style;
    styleLoading.current = true;
    map.setStyle(style);
    map.once("style.load", () => {
      styleLoading.current = false;
      registry.refresh();
    });
  }, [map, style, registry]);

  // Push the shared stack to MapLibre and deck. A MapLibre registration is rebuilt only when its
  // `version` changes; a stack change moves its layers; an error or leaving the stack removes them.
  useEffect(() => {
    if (!map) return;
    const records = owned.current;
    const apply = () => {
      if (styleLoading.current) return;
      const stack = registry.stack();
      const statuses = registry.statuses();
      const live = new Set(stack.map((s) => s.id));
      for (const [id, rec] of records) {
        if (!live.has(id)) {
          removeOwned(map, rec);
          records.delete(id);
        }
      }
      // Top to bottom, so every layer a lower one is drawn under already exists.
      for (let i = stack.length - 1; i >= 0; i--) {
        const item = stack[i]!;
        if (item.kind !== "maplibre") continue;
        const rec = records.get(item.id);
        if (statuses.get(item.id)?.status === "error") {
          if (rec) removeOwned(map, rec);
          records.delete(item.id);
          continue;
        }
        const before = layerAbove(stack, i, records, map);
        const version = registry.entry(item.id)?.version;
        // Drawn already at this version, and still on the map (a style change removes them).
        const intact =
          !!rec &&
          rec.layerIds.every((id) => map.getLayer(id)) &&
          rec.sourceIds.every((id) => map.getSource(id));
        if (rec && version !== undefined && rec.version === version && intact) {
          if (rec.beforeId !== before) {
            for (const id of rec.layerIds) map.moveLayer(id, before);
            rec.beforeId = before;
          }
          continue;
        }
        let bundle: Bundle;
        try {
          bundle = asBundle(registry.create(item.id, before));
        } catch (e) {
          if (rec) removeOwned(map, rec);
          records.delete(item.id);
          registry.setStatus(item.id, {
            status: "error",
            component: item.id,
            error: { code: "layer_failed", message: e instanceof Error ? e.message : String(e) },
          });
          continue;
        }
        if (rec) removeOwned(map, rec);
        const sourceIds = Object.keys(bundle.sources);
        for (const id of sourceIds) {
          if (map.getSource(id)) map.removeSource(id);
          map.addSource(id, bundle.sources[id] as maplibregl.SourceSpecification);
        }
        for (const layer of bundle.layers) {
          if (map.getLayer(layer.id)) map.removeLayer(layer.id);
          map.addLayer(layer, before);
        }
        records.set(item.id, {
          version,
          beforeId: before,
          layerIds: bundle.layers.map((l) => l.id),
          sourceIds,
        });
      }
      const deckLayers: unknown[] = [];
      for (const item of stack) {
        if (item.kind !== "deck" || statuses.get(item.id)?.status === "error") continue;
        let made: unknown;
        try {
          made = registry.create(item.id, item.beforeId);
        } catch (e) {
          registry.setStatus(item.id, {
            status: "error",
            component: item.id,
            error: { code: "layer_failed", message: e instanceof Error ? e.message : String(e) },
          });
          continue;
        }
        if (made) deckLayers.push(made);
      }
      overlayRef.current?.setProps({ layers: deckLayers as never[] });
    };
    apply();
    return registry.subscribe(apply);
  }, [map, registry]);

  const ctx = useMemo(() => ({ registry, map }), [registry, map]);

  const all = [...statuses.entries()];
  const errors = all.filter(([, v]) => v.status === "error");
  const loaded = idle || all.some(([, v]) => v.status !== "loading");
  const wrapped = Children.toArray(children).map((child, i) => (
    <LayerBoundary key={i} registry={registry} id={`child:${i}`} name={childName(child)}>
      {child}
    </LayerBoundary>
  ));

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
      <GeoMapContext.Provider value={ctx}>{wrapped}</GeoMapContext.Provider>
      {errors.length > 0 && (
        <div style={{ position: "absolute", left: 16, bottom: 16, zIndex: 3, display: "flex", flexDirection: "column", gap: 8 }}>
          {errors.map(([id, layer]) => (
            <LayerErrorCard key={id} layer={layer} onRetry={onRetry} />
          ))}
        </div>
      )}
      {!loaded && <MapLoading />}
    </div>
  );
}
