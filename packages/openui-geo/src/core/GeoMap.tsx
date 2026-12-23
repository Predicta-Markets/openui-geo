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
import { ProjectedTag } from "./ProjectedTag";
import { MAP_BACKGROUND } from "./palette";
import { GeoMapContext, LayerRegistry } from "./layer-registry";
import type { StackItem } from "./layer-stack";
import { DEFAULT_STATE, drawnLayers, isLabelLayer, restyle, sameState, styleLayers, zoomInRange, type DrawnLayer, type LayerState } from "./layer-style";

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
  /** The marked label layers (LABEL_METADATA_KEY). In the upper band they are kept above the other layers. */
  labelIds: string[];
  sourceIds: string[];
  /** Each drawn layer's opacity property and base value, to change its state without a rebuild. */
  layers: DrawnLayer[];
  /** The state the layers were last drawn with. */
  applied: LayerState;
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
 * The first drawn MapLibre layer of `stack[j]`, if one is drawn (not in error, not loading). In the
 * upper band its labels are skipped: they sit above every other layer (see `liftLabels`), so a
 * layer drawn under them would land above the rest of the stack.
 */
function drawnAt(stack: readonly StackItem[], j: number, records: Map<string, Owned>, map: maplibregl.Map): string | undefined {
  const item = stack[j];
  if (!item || item.kind !== "maplibre") return undefined;
  const rec = records.get(item.id);
  if (!rec) return undefined;
  const first = item.beforeLabels ? rec.layerIds[0] : rec.layerIds.find((id) => !rec.labelIds.includes(id));
  return first && map.getLayer(first) ? first : undefined;
}

/**
 * Moves the marked label layers of the upper band to the top of the map, in stack order, so an
 * overlay drawn above a layer (UncertaintyLayer's hatch or fade) never covers its labels. Labels
 * of the lower band stay where they are: that band is under the basemap labels on purpose.
 */
function liftLabels(stack: readonly StackItem[], records: Map<string, Owned>, map: maplibregl.Map): void {
  for (const item of stack) {
    if (item.kind !== "maplibre" || item.beforeLabels) continue;
    for (const id of records.get(item.id)?.labelIds ?? []) if (map.getLayer(id)) map.moveLayer(id);
  }
}

/**
 * The MapLibre layer that stack item `i` is drawn under. A lower-band item (beforeLabels) stays in
 * the lower band: the first drawn layer above it there, else the basemap labels, else (with no
 * labels in the style) the bottom of the upper band. An upper-band item uses the whole stack.
 * Undefined means the top of the map.
 */
function resolveBefore(
  stack: readonly StackItem[],
  i: number,
  records: Map<string, Owned>,
  map: maplibregl.Map,
  labelsId: string | undefined,
): string | undefined {
  if (stack[i]!.beforeLabels) {
    for (let j = i + 1; j < stack.length && stack[j]!.beforeLabels; j++) {
      const drawn = drawnAt(stack, j, records, map);
      if (drawn) return drawn;
    }
    if (labelsId && map.getLayer(labelsId)) return labelsId;
  }
  for (let j = i + 1; j < stack.length; j++) {
    const drawn = drawnAt(stack, j, records, map);
    if (drawn) return drawn;
  }
  return undefined;
}

/** The first symbol layer of the basemap style, which is where `beforeLabels` layers go. */
function firstSymbolLayer(map: maplibregl.Map): string | undefined {
  const layers = (map.getStyle?.() as { layers?: { id: string; type: string }[] } | undefined)?.layers ?? [];
  return layers.find((l) => l.type === "symbol")?.id;
}

/**
 * Whether the map's first style has loaded. MapLibre refuses addSource before that, and a layer's
 * data can arrive first. `getStyle` is undefined until then; a map without `getStyle` is treated
 * as ready.
 */
function styleIsIn(map: maplibregl.Map): boolean {
  if (typeof map.getStyle !== "function") return true;
  try {
    return map.getStyle() !== undefined;
  } catch {
    return false;
  }
}

/**
 * deck.gl's MapLibre overlay (9.x) reads `map.transform.height`, `.elevation` and `._nearZ` to scale
 * the near and far planes. maplibre-gl 6 removed `map.transform`, so an interleaved deck layer such
 * as PointLayer or HexLayer threw "Cannot read properties of undefined (reading 'height')" on every
 * frame. When the map has no `transform`, this adds the few fields deck reads. `height` is the
 * canvas height in CSS pixels, which is what maplibre-gl 5's transform held.
 */
export function patchTransform(map: maplibregl.Map): void {
  const m = map as unknown as { transform?: unknown };
  if (m.transform !== undefined) return;
  Object.defineProperty(m, "transform", {
    configurable: true,
    value: {
      get height() {
        return map.getCanvas().clientHeight;
      },
      elevation: 0,
    },
  });
}

function childName(child: ReactNode): string {
  if (isValidElement(child) && typeof child.type !== "string") {
    const t = child.type as { displayName?: string; name?: string };
    return t.displayName ?? t.name ?? "Layer";
  }
  return "Layer";
}

/** The camera: `[longitude, latitude]` of the centre and the zoom. */
export interface MapView {
  center: [number, number];
  zoom: number;
}

export const DEFAULT_CENTER: [number, number] = [0, 20];
export const DEFAULT_ZOOM = 2;

/** Two cameras this close are the same view (degrees and zoom levels). */
const VIEW_EPSILON = { center: 1e-6, zoom: 1e-4 };
/** How many reported views are kept while waiting for the parent to echo them. */
const MAX_ECHOES = 32;

function sameView(a: MapView, b: MapView): boolean {
  return (
    Math.abs(a.center[0] - b.center[0]) < VIEW_EPSILON.center &&
    Math.abs(a.center[1] - b.center[1]) < VIEW_EPSILON.center &&
    Math.abs(a.zoom - b.zoom) < VIEW_EPSILON.zoom
  );
}

export interface GeoMapProps {
  /** `[longitude, latitude]` of the view centre. */
  center?: [number, number];
  zoom?: number;
  /**
   * A controlled camera. When set it overrides `center` and `zoom`, and the map moves to it only
   * when it differs from the live camera, so a drag in progress is not snapped back. A map created
   * with a controlled view cannot be rotated or tilted: the view holds only centre and zoom.
   */
  view?: MapView;
  /** Called on every move the user makes (drag, zoom). Programmatic moves do not call it. */
  onMove?: (view: MapView) => void;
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
  background: MAP_BACKGROUND,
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
// The Projected tag sits over the top centre of the map: the one corner no control uses (zoom is
// top left, LayerControl top right, layer errors bottom left, the legend and attribution bottom
// right). It is absolutely placed, so it takes no space and moves nothing.
const projectedOverlay: CSSProperties = {
  position: "absolute",
  top: 16,
  left: "50%",
  transform: "translateX(-50%)",
  zIndex: 2,
  pointerEvents: "none",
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
  center: centerProp = DEFAULT_CENTER,
  zoom: zoomProp = DEFAULT_ZOOM,
  view,
  onMove,
  basemap = "light",
  height = 420,
  children,
  onRetry,
}: GeoMapProps) {
  const center = view ? view.center : centerProp;
  const zoom = view ? view.zoom : zoomProp;
  const onMoveRef = useRef(onMove);
  onMoveRef.current = onMove;
  // True while GeoMap itself moves the camera, so its own jumpTo is not reported as a user move.
  const moving = useRef(false);
  // Views GeoMap reported that the parent has not yet sent back. A parent echoes each move through
  // state, a frame late; an echo of one of these must not move the map back to an older frame.
  const echoes = useRef<MapView[]>([]);
  const container = useRef<HTMLDivElement>(null);
  const [map, setMap] = useState<maplibregl.Map | null>(null);
  const overlayRef = useRef<MapboxOverlay | null>(null);
  // False until the first style has loaded: MapLibre refuses addSource before that.
  const styleReady = useRef(false);
  const registry = useMemo(() => new LayerRegistry(), []);
  const owned = useRef(new Map<string, Owned>());
  const statuses = useSyncExternalStore(registry.subscribe, registry.statuses);
  const projectedShown = useSyncExternalStore(registry.subscribe, registry.anyProjectedVisible);
  const [idle, setIdle] = useState(false);
  const initial = useRef({ center, zoom, style: resolveBasemap(basemap), controlled: view !== undefined });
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
      // A controlled camera shares only centre and zoom, so it stays north up and flat: no rotate
      // or tilt gesture can move one synced map away from the other.
      ...(initial.current.controlled ? { dragRotate: false, pitchWithRotate: false, touchPitch: false, maxPitch: 0 } : {}),
    });
    if (initial.current.controlled) {
      m.touchZoomRotate.disableRotation();
      m.keyboard.disableRotation();
    }
    styleReady.current = false;
    patchTransform(m);
    const overlay = new MapboxOverlay({ interleaved: true, layers: [] });
    m.addControl(overlay as unknown as maplibregl.IControl);
    overlayRef.current = overlay;
    m.once("idle", () => setIdle(true));
    // Where `beforeLabels` layers go. Looked up on every style load, before the layers are redrawn.
    m.on("style.load", () => {
      registry.setLabelsId(firstSymbolLayer(m));
      if (!styleReady.current) {
        styleReady.current = true;
        // A layer whose data arrived before the style did is drawn now.
        registry.refresh();
      }
    });
    setMap(m);
    return () => {
      overlayRef.current = null;
      setMap(null);
      m.remove();
    };
  }, [registry]);

  // Reports the user's own moves. MapLibre fires `move` for jumpTo too, so GeoMap's moves are skipped.
  useEffect(() => {
    if (!map) return;
    const onUserMove = () => {
      if (moving.current || !onMoveRef.current) return;
      const c = map.getCenter();
      const next = { center: [c.lng, c.lat], zoom: map.getZoom() } as MapView;
      echoes.current = [...echoes.current.slice(-(MAX_ECHOES - 1)), next];
      onMoveRef.current(next);
    };
    map.on("move", onUserMove);
    return () => {
      map.off("move", onUserMove);
    };
  }, [map]);

  const firstView = useRef(true);
  useEffect(() => {
    if (!map) return;
    if (firstView.current) {
      firstView.current = false;
      return;
    }
    if (view) {
      // The parent echoing a view GeoMap reported: the map is already there or past it. Keep the
      // user's latest camera and forget the echoes up to this one.
      const echo = echoes.current.findIndex((e) => sameView(e, { center, zoom }));
      if (echo >= 0) {
        echoes.current = echoes.current.slice(echo + 1);
        return;
      }
      // A controlled view that matches the live camera is already shown: do not move the map.
      const c = map.getCenter();
      if (sameView({ center: [c.lng, c.lat], zoom: map.getZoom() }, { center, zoom })) return;
      echoes.current = [];
    }
    moving.current = true;
    try {
      map.jumpTo({ center, zoom });
    } finally {
      moving.current = false;
    }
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
      if (styleLoading.current || !styleIsIn(map)) return;
      const stack = registry.stack();
      const statuses = registry.statuses();
      const labelsId = registry.labelsId();
      const live = new Set(stack.map((s) => s.id));
      for (const [id, rec] of records) {
        if (!live.has(id)) {
          removeOwned(map, rec);
          records.delete(id);
        }
      }
      // Set when a layer is added or moved, which may put it above an upper-band layer's labels.
      let moved = false;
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
        const before = resolveBefore(stack, i, records, map, labelsId);
        const state = registry.effective(item.id) ?? DEFAULT_STATE;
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
            moved = true;
          }
          // A toggle or fade changes the drawn layers in place; no source or layer is rebuilt.
          if (!sameState(rec.applied, state)) {
            restyle(map, rec.layers, state);
            rec.applied = state;
          }
          continue;
        }
        let bundle: Bundle;
        try {
          bundle = asBundle(registry.create(item.id, before, state));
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
        // The shared state goes into the spec, so a first draw or a rebuild shows it too.
        const styled = styleLayers(bundle.layers, state);
        for (const layer of styled) {
          if (map.getLayer(layer.id)) map.removeLayer(layer.id);
          map.addLayer(layer, before);
        }
        moved = true;
        records.set(item.id, {
          version,
          beforeId: before,
          layerIds: styled.map((l) => l.id),
          labelIds: styled.filter(isLabelLayer).map((l) => l.id),
          sourceIds,
          layers: drawnLayers(bundle.layers),
          applied: state,
        });
      }
      if (moved) liftLabels(stack, records, map);
      const deckLayers: unknown[] = [];
      // deck.gl has no zoom range, so the zoom check is made here and passed as `visible`.
      const zoom = map.getZoom();
      for (let i = 0; i < stack.length; i++) {
        const item = stack[i]!;
        if (item.kind !== "deck" || statuses.get(item.id)?.status === "error") continue;
        const state = registry.effective(item.id) ?? DEFAULT_STATE;
        let made: unknown;
        try {
          made = registry.create(item.id, resolveBefore(stack, i, records, map, labelsId), {
            ...state,
            visible: state.visible && zoomInRange(zoom, state),
          });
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
    const onZoom = () => apply();
    map.on("zoomend", onZoom);
    const unsubscribe = registry.subscribe(apply);
    return () => {
      unsubscribe();
      map.off("zoomend", onZoom);
    };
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
      {projectedShown && (
        <div style={projectedOverlay}>
          <ProjectedTag />
        </div>
      )}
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
