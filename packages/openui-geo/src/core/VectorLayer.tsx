// VectorLayer: colours a vector dataset by a column, drawn from geo-server's vector tiles.
// The props arrive here already checked by the OpenUI schema; this file checks them again against
// the tiles. The dataset is an ID (rule 1): this file never sees coordinates.
import { useEffect, useRef } from "react";
import * as maplibregl from "maplibre-gl";
import { GeoError } from "./errors";
import { useDataset, useProjectionPeriods, useTileJson } from "./hooks";
import { filterExpression, highlightFilter, NO_MATCH, withPeriod, type PeriodSelection, type VectorFilter } from "./filter";
import { useGeoMap, usePeriod, useRegisterLayer, useReportLayerStatus, useScenario, type LayerOptions, type LayerStatus } from "./layer-registry";
import {
  categoricalScale,
  colorExpression,
  colorFor,
  formatValue,
  numericScale,
  type CategoryValue,
  type ClassesSpec,
  type Scale,
  type ScaleKind,
} from "./scale";
import { OBSERVED_LINE_PAINT, PROJECTED_LINE_PAINT, isProjectedFor, periodYear, projectedLabel, type LayerProjectedMeta } from "./projected";
import { missingColumn, tileLayerInfo, toSource, type TileJson, type TileSourceSpec } from "./tilejson";
import { scenarioFilter, type ScenarioFilter } from "./scenario-source";

export interface VectorLayerProps extends LayerOptions {
  /** Layer id, unique on the map. MapLegend refers to the layer by it. */
  id: string;
  /** Dataset ID (`ds_` or `proj_`). */
  dataset: string;
  /** Column to colour by. */
  colorBy: string;
  scale: ScaleKind;
  /** Every class boundary, both outer ends included (numeric scales). */
  breaks?: number[];
  classes?: ClassesSpec;
  /** Category values in colour order (categorical). */
  categories?: CategoryValue[];
  filter?: VectorFilter;
  /** Column shown on each area in the tooltip. */
  label?: string;
  /**
   * Internal, not in the OpenUI schema: a scenario or period filter from scenario-source, ANDed
   * with `filter`. Its columns must be in the tiles, or the layer reports `invalid_props`.
   */
  extraFilter?: ScenarioFilter;
}

/**
 * What MapLegend reads from a VectorLayer. `projected` is never a prop: it is decided per period
 * from the projection's `is_projected` (see projected.ts), with the dataset kind as the fallback.
 * `hasNoData` is reserved for the legend's "No data" row. No source says yet whether a layer has
 * areas without a value, so VectorLayer leaves it unset (a follow-up).
 */
export interface VectorLayerMeta extends LayerProjectedMeta {
  /** Discriminator shared with RasterLayerMeta: a legend reads it to pick its layout. */
  kind: "vector";
  colorBy: string;
  scale: Scale;
  hasNoData?: boolean;
}

/** The MapLibre source and layers for one VectorLayer, and the scale its colours come from. */
export interface VectorBundle {
  sources: Record<string, TileSourceSpec>;
  layers: maplibregl.LayerSpecification[];
  scale: Scale;
}

const NO_LAYERS = { sources: {}, layers: [] as maplibregl.LayerSpecification[] };

/** The scale the props describe. */
export function scaleFor(p: VectorLayerProps): Scale {
  if (p.scale === "categorical") return categoricalScale(p.categories ?? []);
  return numericScale(p.scale, { breaks: p.breaks, classes: p.classes });
}

/**
 * The filter for the fill and outline: the model's filter and the scenario filter (both must
 * hold), joined with the period when one is set.
 */
function areaFilter(p: VectorLayerProps, period: PeriodSelection | undefined): unknown[] | undefined {
  const parts: unknown[] = [];
  if (p.filter) parts.push(filterExpression(p.filter));
  if (p.extraFilter) parts.push(p.extraFilter.expression);
  const own = parts.length === 0 ? undefined : parts.length === 1 ? (parts[0] as unknown[]) : ["all", ...parts];
  return withPeriod(period, own);
}

/**
 * The MapLibre source and layers for one VectorLayer, given its TileJSON. Throws a GeoError
 * (`invalid_props`) when the tiles lack a column the layer needs, or the scale is invalid.
 * `period` is the period selected for this layer's dataset, if any: its column must be in the
 * tiles too. `tiles` is passed to MapLibre as the server gave it; this function builds no tile URL.
 */
export function buildVectorBundle(
  p: VectorLayerProps,
  tilejson: TileJson,
  projected: boolean,
  period?: PeriodSelection,
): VectorBundle {
  const info = tileLayerInfo(tilejson);
  const needed = [p.colorBy, p.filter?.column, p.label, "pcode", period?.field, ...(p.extraFilter?.columns ?? [])].filter(
    (c): c is string => !!c,
  );
  const problem = missingColumn(info, needed);
  if (problem) throw new GeoError("invalid_props", problem);

  let scale: Scale;
  try {
    scale = scaleFor(p);
  } catch (e) {
    throw new GeoError("invalid_props", e instanceof Error ? e.message : String(e));
  }

  const area = areaFilter(p, period);
  const filter = area ? { filter: area as maplibregl.FilterSpecification } : {};
  const common = { source: p.id, "source-layer": info.sourceLayer };
  const layers: maplibregl.LayerSpecification[] = [
    {
      id: `${p.id}-fill`,
      type: "fill",
      ...common,
      paint: {
        "fill-color": colorExpression(p.colorBy, scale) as maplibregl.ExpressionSpecification,
        "fill-opacity": 0.8,
      },
      ...filter,
    },
    {
      id: `${p.id}-line`,
      type: "line",
      ...common,
      // Projected areas get a dashed outline; observed areas a plain white one (projected.ts).
      paint: projected ? { ...PROJECTED_LINE_PAINT } : { ...OBSERVED_LINE_PAINT },
      ...filter,
    },
    {
      id: `${p.id}-highlight`,
      type: "line",
      ...common,
      filter: withPeriod(period, highlightFilter(undefined)) as maplibregl.FilterSpecification,
      paint: { "line-color": "#111827", "line-width": 2.5 },
    },
  ];
  return { sources: { [p.id]: toSource(tilejson) }, layers, scale };
}

export function VectorLayer(callerProps: VectorLayerProps) {
  const map = useGeoMap();
  const dataset = useDataset(callerProps.dataset);
  const tiles = useTileJson(callerProps.dataset);
  const period = usePeriod(callerProps.dataset);
  // Projected styling follows `is_projected` for the period shown. The periods query only feeds
  // styling: the tiles still draw if it fails, and then the dataset kind decides (see projected.ts).
  const isProjection = dataset.data?.kind === "projection";
  const periods = useProjectionPeriods(isProjection ? callerProps.dataset : null);
  const projected = isProjectedFor(periods.data, periodYear(period), isProjection);
  // A projection layer with no scenario of its own follows the map's ScenarioControl. Other layers
  // ignore the map's scenario, so a ScenarioControl never changes them.
  const scenario = useScenario();
  const props: VectorLayerProps =
    callerProps.extraFilter === undefined && isProjection && scenario !== undefined
      ? { ...callerProps, extraFilter: scenarioFilter({ scenario }) }
      : callerProps;

  let bundle: VectorBundle | undefined;
  let problem: GeoError | undefined;
  if (tiles.data && dataset.status !== "loading") {
    try {
      bundle = buildVectorBundle(props, tiles.data, projected, period);
    } catch (e) {
      problem = e instanceof GeoError ? e : new GeoError("invalid_props", String(e));
    }
  }

  const failed = problem ?? (dataset.status === "error" ? dataset.error : tiles.status === "error" ? tiles.error : undefined);
  const status: LayerStatus = failed
    ? {
        status: "error",
        component: "VectorLayer",
        dataset: props.dataset,
        error: { code: failed.code, message: failed.message, httpStatus: failed.status },
      }
    : bundle
      ? { status: "ready", component: "VectorLayer", dataset: props.dataset }
      : { status: "loading", component: "VectorLayer", dataset: props.dataset };
  useReportLayerStatus(props.id, status);

  // Everything the drawn layers depend on. A change rebuilds them; a status change never does.
  // It stays "pending" until the bundle exists (TileJSON and dataset both resolved), so the first
  // draw happens whichever of the two responses arrives last.
  const version = bundle && tiles.data
    ? JSON.stringify([
        props.colorBy,
        props.scale,
        props.breaks,
        props.classes,
        props.categories,
        props.filter,
        props.extraFilter,
        projected,
        tiles.data.tiles,
      ])
    : "pending";
  const meta: VectorLayerMeta | undefined = bundle
    ? { kind: "vector", colorBy: props.colorBy, scale: bundle.scale, projected }
    : undefined;

  // The registration reads the latest bundle and props when GeoMap asks for the layer.
  const latest = useRef({ bundle, props, period, projected });
  latest.current = { bundle, props, period, projected };

  // A period change applies in place: setFilter on the fill and outline, so the source and the
  // layers stay on the map and the tiles are not fetched again. A layer not yet drawn gets the
  // period from buildVectorBundle when it is built.
  const filterKey = JSON.stringify(props.filter ?? null);
  const periodKey = period ? `${period.field}=${period.value}` : "";
  useEffect(() => {
    if (!map) return;
    const area = areaFilter(latest.current.props, latest.current.period) as maplibregl.FilterSpecification | undefined;
    for (const layer of [`${props.id}-fill`, `${props.id}-line`]) {
      if (map.getLayer(layer)) map.setFilter(layer, area ?? null);
    }
    // The highlight is cleared, not moved: the next hover sets it again, filtered by the new period.
    const highlight = `${props.id}-highlight`;
    if (map.getLayer(highlight)) {
      map.setFilter(highlight, withPeriod(latest.current.period, NO_MATCH) as maplibregl.FilterSpecification);
    }
  }, [map, props.id, periodKey, filterKey]);
  // The shared props go in `style`: GeoMap draws them from the effective state, and a change
  // updates the layer in place (see useRegisterLayer), without rebuilding its sources.
  useRegisterLayer({
    id: props.id,
    kind: "maplibre",
    order: props.order,
    version,
    meta,
    style: { visible: props.visible, opacity: props.opacity, minZoom: props.minZoom, maxZoom: props.maxZoom, beforeLabels: props.beforeLabels },
    create: () => latest.current.bundle ?? NO_LAYERS,
  });

  useHover(map, props.id, () => latest.current);
  return null;
}

interface HoverState {
  bundle: VectorBundle | undefined;
  props: VectorLayerProps;
  period: PeriodSelection | undefined;
  projected: boolean;
}

/** Highlights the hovered area and shows a tooltip with its label and coloured value. */
function useHover(map: maplibregl.Map | null, id: string, state: () => HoverState): void {
  useEffect(() => {
    if (!map) return;
    const fill = `${id}-fill`;
    const highlight = `${id}-highlight`;
    let popup: maplibregl.Popup | undefined;

    const clear = () => {
      if (map.getLayer(highlight)) map.setFilter(highlight, NO_MATCH as maplibregl.FilterSpecification);
      popup?.remove();
      popup = undefined;
    };
    const onMove = (e: maplibregl.MapLayerMouseEvent) => {
      const feature = e.features?.[0];
      if (!feature) return;
      const { bundle, props, period, projected } = state();
      const pcode = feature.properties?.pcode as string | number | undefined;
      if (map.getLayer(highlight)) {
        map.setFilter(highlight, withPeriod(period, highlightFilter(pcode)) as maplibregl.FilterSpecification);
      }
      if (!bundle) return;
      const name = feature.properties?.[props.label ?? "pcode"];
      const value = feature.properties?.[props.colorBy];
      popup ??= new maplibregl.Popup({ closeButton: false, closeOnClick: false, offset: 8 });
      popup.setLngLat(e.lngLat).setDOMContent(tooltip(name, value, bundle.scale, projected)).addTo(map);
    };

    map.on("mousemove", fill, onMove);
    map.on("mouseleave", fill, clear);
    return () => {
      map.off("mousemove", fill, onMove);
      map.off("mouseleave", fill, clear);
      clear();
    };
  }, [map, id]);
}

/**
 * Tooltip body as DOM nodes, so label and value text are never parsed as HTML. A projected value
 * says so in the text and in the aria label.
 */
export function tooltip(name: unknown, value: unknown, scale: Scale, projected = false, units?: string): HTMLElement {
  const root = document.createElement("div");
  root.style.cssText = "font: 12px Inter, system-ui, sans-serif; color: #111827";
  root.setAttribute("role", "tooltip");
  const title = document.createElement("div");
  title.style.fontWeight = "600";
  title.textContent = name === undefined || name === null ? "" : String(name);

  const row = document.createElement("div");
  row.style.cssText = "display: flex; align-items: center; gap: 6px; color: #374151";
  const swatch = document.createElement("span");
  swatch.style.cssText = "display: inline-block; width: 10px; height: 10px; border-radius: 2px";
  const numeric = typeof value === "number" && scale.kind !== "categorical";
  swatch.style.background = colorFor(scale, value);
  const raw = numeric ? formatValue(value as number, scale, units) : value === undefined || value === null ? "No value" : String(value);
  const text = projectedLabel(raw, projected);
  row.append(swatch, document.createTextNode(text));

  root.append(title, row);
  root.setAttribute("aria-label", projectedLabel(`${title.textContent}, ${raw}`, projected));
  return root;
}
