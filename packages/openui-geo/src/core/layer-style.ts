// The shared layer props, turned into what MapLibre and deck.gl draw: visibility, opacity and the
// zoom range. Pure functions, so GeoMap can build a layer from its state and update it in place.
import type * as maplibregl from "maplibre-gl";

/** What a layer draws with: the effective state after schema props and user overrides. */
export interface LayerState {
  visible: boolean;
  /** 0 to 1, multiplied into the layer's own base opacity. */
  opacity: number;
  minZoom?: number;
  maxZoom?: number;
}

export const DEFAULT_STATE: LayerState = { visible: true, opacity: 1 };

/**
 * The MapLibre `metadata` key that marks a layer's labels. GeoMap draws marked layers of the upper
 * band above every other upper-band layer, so an overlay (UncertaintyLayer's hatch or fade) never
 * covers them. ChangeLayer marks its value labels.
 */
export const LABEL_METADATA_KEY = "openui-geo:label";

/** The metadata to put on a label layer so GeoMap keeps it above the overlays. */
export const LABEL_METADATA = { [LABEL_METADATA_KEY]: true } as const;

/** Whether a layer spec is marked as labels (see LABEL_METADATA_KEY). */
export function isLabelLayer(layer: maplibregl.LayerSpecification): boolean {
  const meta = (layer as { metadata?: unknown }).metadata;
  return !!meta && typeof meta === "object" && (meta as Record<string, unknown>)[LABEL_METADATA_KEY] === true;
}

/** The paint property that carries opacity for a MapLibre layer type, or undefined when none does. */
export function opacityProperty(type: string): "fill-opacity" | "line-opacity" | "raster-opacity" | undefined {
  if (type === "fill") return "fill-opacity";
  if (type === "line") return "line-opacity";
  if (type === "raster") return "raster-opacity";
  return undefined;
}

/** The base opacity a layer was built with (fill 0.8 in VectorLayer, lines 1 by default). */
export function baseOpacity(layer: maplibregl.LayerSpecification): number {
  const prop = opacityProperty(layer.type);
  const value = prop ? (layer.paint as Record<string, unknown> | undefined)?.[prop] : undefined;
  return typeof value === "number" ? value : 1;
}

/**
 * The MapLibre specs for one layer, scaled by `state`: hidden through `layout.visibility`, faded
 * by multiplying each layer's own base opacity, and given the zoom range. Base specs are not changed.
 */
export function styleLayers(layers: readonly maplibregl.LayerSpecification[], state: LayerState): maplibregl.LayerSpecification[] {
  return layers.map((layer) => {
    const prop = opacityProperty(layer.type);
    return {
      ...layer,
      layout: { ...(layer.layout ?? {}), visibility: state.visible ? "visible" : "none" },
      ...(state.minZoom !== undefined ? { minzoom: state.minZoom } : {}),
      ...(state.maxZoom !== undefined ? { maxzoom: state.maxZoom } : {}),
      ...(prop ? { paint: { ...layer.paint, [prop]: baseOpacity(layer) * state.opacity } } : {}),
    } as maplibregl.LayerSpecification;
  });
}

/** Whether two states draw the same way. */
export function sameState(a: LayerState | undefined, b: LayerState): boolean {
  return (
    !!a &&
    a.visible === b.visible &&
    a.opacity === b.opacity &&
    a.minZoom === b.minZoom &&
    a.maxZoom === b.maxZoom
  );
}

/** Whether the map zoom is inside the layer's range: at least minZoom, below maxZoom (as MapLibre counts it). */
export function zoomInRange(zoom: number, state: LayerState): boolean {
  return (state.minZoom === undefined || zoom >= state.minZoom) && (state.maxZoom === undefined || zoom < state.maxZoom);
}

/** The per-layer facts GeoMap needs to change a drawn layer's state without rebuilding it. */
export interface DrawnLayer {
  id: string;
  prop: "fill-opacity" | "line-opacity" | "raster-opacity" | undefined;
  base: number;
}

export function drawnLayers(layers: readonly maplibregl.LayerSpecification[]): DrawnLayer[] {
  return layers.map((l) => ({ id: l.id, prop: opacityProperty(l.type), base: baseOpacity(l) }));
}

/** Applies a state to layers already on the map, with setters only (no rebuild). */
export function restyle(map: maplibregl.Map, layers: readonly DrawnLayer[], state: LayerState): void {
  for (const l of layers) {
    map.setLayoutProperty(l.id, "visibility", state.visible ? "visible" : "none");
    if (l.prop) map.setPaintProperty(l.id, l.prop, l.base * state.opacity);
    map.setLayerZoomRange(l.id, state.minZoom ?? 0, state.maxZoom ?? 24);
  }
}
