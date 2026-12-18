// RasterLayer: draws a raster dataset (a COG) with a colormap and a fixed range, from geo-server's
// raster TileJSON. The props arrive already checked by the OpenUI schema; this file checks the
// dataset kind and reports the server's answer. The dataset is an ID (rule 1): no coordinates here.
import { useRef } from "react";
import type * as maplibregl from "maplibre-gl";
import { GeoError } from "./errors";
import { useDataset, useTileJson } from "./hooks";
import { useRegisterLayer, useReportLayerStatus, type LayerOptions, type LayerStatus } from "./layer-registry";
import type { RasterColormap } from "./raster-colormaps";
import { rescaleParam, toRasterSource, type RasterSourceSpec, type TileJson } from "./tilejson";
import type { VectorLayerMeta } from "./VectorLayer";

export interface RasterLayerProps extends LayerOptions {
  /** Layer id, unique on the map. MapLegend refers to the layer by it. */
  id: string;
  /** Raster dataset ID (`ds_`). */
  dataset: string;
  /** Allow-listed colormap name. */
  colormap: RasterColormap;
  /** `[min, max]` in data units; values outside it take the end colours. */
  range: [number, number];
  /** Optional band expression such as `(b2-b1)/(b2+b1)`; geo-server evaluates it per pixel. */
  bandExpression?: string;
  /** Short unit shown on the legend, such as `mm`. */
  units?: string;
}

/**
 * What MapLegend reads from a RasterLayer. `units` is the layer's own; a legend may override it.
 * `kind` tells the legend which layout to draw (the gradient, not the class ramp).
 */
export interface RasterLayerMeta {
  kind: "raster";
  colormap: RasterColormap;
  range: [number, number];
  units?: string;
}

/** Any layer's legend metadata: a legend reads `kind` to choose its layout. */
export type LayerMeta = VectorLayerMeta | RasterLayerMeta;

/** The MapLibre source and layers for one RasterLayer. */
export interface RasterBundle {
  sources: Record<string, RasterSourceSpec>;
  layers: maplibregl.LayerSpecification[];
  meta: RasterLayerMeta;
}

const NO_LAYERS = { sources: {}, layers: [] as maplibregl.LayerSpecification[] };

/**
 * The MapLibre source and one raster layer, given the raster TileJSON. The source is the
 * server's `tiles` unchanged; the colormap, rescale and expression are already in that URL.
 */
export function buildRasterBundle(p: RasterLayerProps, tilejson: TileJson): RasterBundle {
  const meta: RasterLayerMeta = { kind: "raster", colormap: p.colormap, range: p.range, ...(p.units ? { units: p.units } : {}) };
  return {
    sources: { [p.id]: toRasterSource(tilejson) },
    layers: [{ id: `${p.id}-raster`, type: "raster", source: p.id }],
    meta,
  };
}

/** The raster query parameters the TileJSON request carries. */
export function rasterParams(p: RasterLayerProps) {
  return {
    colormap: p.colormap,
    rescale: rescaleParam(p.range),
    ...(p.bandExpression ? { expression: p.bandExpression } : {}),
  };
}

export function RasterLayer(props: RasterLayerProps) {
  // A non-finite range (possible when a host uses this component directly, without the schema)
  // becomes a layer error instead of a throw during render; no TileJSON request is made for it.
  let params: ReturnType<typeof rasterParams> | undefined;
  let paramProblem: GeoError | undefined;
  try {
    params = rasterParams(props);
  } catch (e) {
    paramProblem = e instanceof GeoError ? e : new GeoError("invalid_props", String(e));
  }
  const dataset = useDataset(props.dataset);
  const tiles = useTileJson(params ? props.dataset : undefined, params);
  const isRaster = dataset.data?.kind === "raster";
  const wrongKind =
    dataset.status === "success" && !isRaster
      ? new GeoError(
          "invalid_props",
          `RasterLayer needs a raster dataset. "${props.dataset}" is a ${dataset.data?.kind ?? "different"} dataset.`,
        )
      : undefined;

  let bundle: RasterBundle | undefined;
  let problem: GeoError | undefined;
  if (tiles.data && isRaster) {
    try {
      bundle = buildRasterBundle(props, tiles.data);
    } catch (e) {
      problem = e instanceof GeoError ? e : new GeoError("invalid_props", String(e));
    }
  }

  // A 400 from the TileJSON request (a rescale or expression the server refused) lands here as
  // the server's own message, shown on the layer's error card.
  const failed =
    paramProblem ??
    wrongKind ??
    problem ??
    (dataset.status === "error" ? dataset.error : tiles.status === "error" ? tiles.error : undefined);
  const status: LayerStatus = failed
    ? {
        status: "error",
        component: "RasterLayer",
        dataset: props.dataset,
        error: { code: failed.code, message: failed.message, httpStatus: failed.status },
      }
    : bundle
      ? { status: "ready", component: "RasterLayer", dataset: props.dataset }
      : { status: "loading", component: "RasterLayer", dataset: props.dataset };
  useReportLayerStatus(props.id, status);

  // Everything the drawn layer depends on. The params are in it, so two layers on one COG with
  // different colormaps or ranges are rebuilt with their own tiles.
  const version = bundle && tiles.data ? JSON.stringify([params, tiles.data.tiles]) : "pending";
  const meta: RasterLayerMeta | undefined = bundle?.meta;

  // The registration reads the latest bundle when GeoMap asks for the layer.
  const latest = useRef<{ bundle: RasterBundle | undefined }>({ bundle: undefined });
  latest.current = { bundle };
  useRegisterLayer({
    id: props.id,
    kind: "maplibre",
    order: props.order,
    version,
    meta,
    style: { visible: props.visible, opacity: props.opacity, minZoom: props.minZoom, maxZoom: props.maxZoom, beforeLabels: props.beforeLabels },
    create: () => latest.current.bundle ?? NO_LAYERS,
  });
  return null;
}
