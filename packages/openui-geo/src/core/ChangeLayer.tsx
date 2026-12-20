// ChangeLayer: a projection joined to its boundary set, each area coloured by how much its value
// changes between a baseline period and the period shown. Diverging blue to orange, centred on 0,
// with signed labels. The model never sends rows or geometry (rule 1): the dataset is a projection ID,
// the values come from one read-only query (rule 3) through projection-adapter.ts, and the areas
// come from the boundary tiles. Controls never call the model (rule 6).
import { useEffect, useMemo, useRef } from "react";
import * as maplibregl from "maplibre-gl";
import { GeoError } from "./errors";
import { useDataset, useProjectionAreas, useProjectionPeriods, useTileJson } from "./hooks";
import { useGeoMap, usePeriod, useRegisterLayer, useReportLayerStatus, useScenario, type LayerOptions, type LayerStatus } from "./layer-registry";
import { type LegendMeta } from "./MapLegend";
import { DEFAULT_SCENARIO, geometryRefOf, type AreaValues, type GeometryRef } from "./projection-adapter";
import { OBSERVED_LINE_PAINT, PROJECTED_LINE_PAINT, isProjectedFor, latestPeriod, periodYear, type LayerProjectedMeta } from "./projected";
import { NO_DATA, TEXT_DARK, TEXT_LIGHT } from "./palette";
import { changeScale, colorFor, formatSigned, type ChangeMeasure, type NumericScale } from "./scale";
import { textColorFor } from "./contrast";
import { LABEL_METADATA } from "./layer-style";
import { missingColumn, tileLayerInfo, toSource, type TileJson, type TileSourceSpec } from "./tilejson";
import { tooltip, type VectorBundle } from "./VectorLayer";

export type { ChangeMeasure } from "./scale";

export interface ChangeLayerProps extends LayerOptions {
  /** Layer id, unique on the map. MapLegend refers to the layer by it. */
  id: string;
  /** A projection ID (`proj_`). */
  dataset: string;
  /** The period changes are measured from. */
  baselinePeriod: number;
  /** The period shown. Default: the map's period (a TimeSlider sets it), else the latest period. */
  period?: number;
  /** The scenario to read. Default `baseline`. */
  scenario?: string;
  /** Absolute change in the value's units, or percent change from the baseline. */
  measure: ChangeMeasure;
}

/** Fill opacity of the areas (the card's ramp treatment). LayerControl's opacity multiplies it. */
export const FILL_OPACITY = 0.8;
/** Above this many joined areas, labels are dropped and the colours and tag stay (a follow-up). */
export const LABEL_LIMIT = 500;
const COMPONENT = "ChangeLayer";

/** One area's change, from its baseline and shown values. Undefined when either is missing. */
export function changeOf(values: AreaValues, measure: ChangeMeasure): number | undefined {
  if (values.baseline === undefined || values.shown === undefined) return undefined;
  const diff = values.shown - values.baseline;
  if (measure === "absolute") return diff;
  if (values.baseline === 0) return undefined;
  return (diff / values.baseline) * 100;
}

/** The change of every area that has both values, keyed by the join key. */
export function changesOf(areas: ReadonlyMap<string, AreaValues>, measure: ChangeMeasure): Map<string, number> {
  const out = new Map<string, number>();
  for (const [key, values] of areas) {
    const change = changeOf(values, measure);
    if (change !== undefined && Number.isFinite(change)) out.set(key, change);
  }
  return out;
}

export interface ChangeBundle extends VectorBundle {
  /** The change of each joined area, by join key (for the tooltip). */
  changes: Map<string, number>;
  scale: NumericScale;
  /** Boundary column the areas join on. */
  key: string;
  /** Boundary column used for labels. */
  label: string;
  units?: string;
  projected: boolean;
}

/**
 * The MapLibre source and layers for one ChangeLayer. `match` expressions are keyed on the join key:
 * feature-state cannot drive `text-field`, so every paint and label value is written in directly.
 * Throws a GeoError (`invalid_props`) when the tiles lack the join or label column.
 */
export function buildChangeBundle(input: {
  id: string;
  geometry: GeometryRef;
  tilejson: TileJson;
  areas: ReadonlyMap<string, AreaValues>;
  measure: ChangeMeasure;
  projected: boolean;
}): ChangeBundle {
  const { id, geometry, tilejson, areas, measure, projected } = input;
  const info = tileLayerInfo(tilejson);
  const problem = missingColumn(info, [geometry.key, geometry.label]);
  if (problem) throw new GeoError("invalid_props", problem);

  const changes = changesOf(areas, measure);
  const values = [...changes.values()];
  const extent = values.length ? { min: Math.min(...values), max: Math.max(...values) } : { min: 0, max: 0 };
  let made: ReturnType<typeof changeScale>;
  try {
    made = changeScale(extent, measure);
  } catch (e) {
    throw new GeoError("invalid_props", e instanceof Error ? e.message : String(e));
  }
  const { scale, units } = made;

  const fillOf = (c: number) => colorFor(scale, c);
  const pairs = <T,>(f: (c: number) => T): unknown[] => [...changes].flatMap(([k, c]) => [k, f(c)]);
  const keyGet = ["get", geometry.key];
  const fillExpr = changes.size ? ["match", keyGet, ...pairs(fillOf), NO_DATA] : NO_DATA;
  const signed = ["match", keyGet, ...pairs((c) => formatSigned(c, measure)), ""];
  const labelsOn = changes.size > 0 && changes.size <= LABEL_LIMIT;
  const textField = ["case", ["==", signed, ""], "", ["concat", ["to-string", ["get", geometry.label]], " ", signed]];
  const textColor = changes.size
    ? ["match", keyGet, ...pairs((c) => textColorFor(fillOf(c), FILL_OPACITY)), TEXT_DARK]
    : TEXT_DARK;

  const common = { source: id, "source-layer": info.sourceLayer };
  const layers: maplibregl.LayerSpecification[] = [
    {
      id: `${id}-fill`,
      type: "fill",
      ...common,
      paint: { "fill-color": fillExpr as maplibregl.ExpressionSpecification, "fill-opacity": FILL_OPACITY },
    },
    {
      id: `${id}-line`,
      type: "line",
      ...common,
      paint: projected ? { ...PROJECTED_LINE_PAINT } : { ...OBSERVED_LINE_PAINT },
    },
  ];
  if (labelsOn) {
    layers.push({
      id: `${id}-label`,
      type: "symbol",
      ...common,
      // GeoMap keeps these above other overlays (UncertaintyLayer), so nothing is drawn over the text.
      metadata: LABEL_METADATA,
      layout: {
        "text-field": textField as maplibregl.ExpressionSpecification,
        "text-size": 12,
      },
      paint: {
        "text-color": textColor as maplibregl.ExpressionSpecification,
        "text-halo-color": TEXT_LIGHT,
        "text-halo-width": 1.5,
      },
    });
  }
  const sources: Record<string, TileSourceSpec> = { [id]: toSource(tilejson) };
  return { sources, layers, scale, changes, key: geometry.key, label: geometry.label, units, projected };
}

/** Which boundary set a projection joins to, or why it cannot be read. */
function geometryOf(record: { kind: string } | undefined, dataset: string): { geometry?: GeometryRef; problem?: GeoError } {
  if (!record) return {};
  if (record.kind !== "projection") {
    return { problem: new GeoError("invalid_props", `"${dataset}" is not a projection, so it cannot be a ChangeLayer.`) };
  }
  try {
    return { geometry: geometryRefOf(record as Parameters<typeof geometryRefOf>[0]) };
  } catch (e) {
    return { problem: e instanceof GeoError ? e : new GeoError("invalid_response", String(e)) };
  }
}

let serial = 0;

export function ChangeLayer(props: ChangeLayerProps) {
  const map = useGeoMap();
  const { id, dataset, baselinePeriod, measure } = props;
  // The period and scenario the map's TimeSlider and ScenarioControl set for this dataset; an
  // explicit prop wins. A period that is not a whole year (see periodYear) is ignored.
  const mapPeriod = periodYear(usePeriod(dataset));
  const mapScenario = useScenario();
  const scenario = props.scenario ?? mapScenario ?? DEFAULT_SCENARIO;

  const record = useDataset(dataset);
  const geo = useMemo(() => geometryOf(record.data, dataset), [record.data, dataset]);
  const tiles = useTileJson(geo.geometry?.dataset ?? null);
  const periods = useProjectionPeriods(record.data?.kind === "projection" ? dataset : null, scenario);

  // The period shown: the explicit prop, then the map's, then the latest in the projection.
  const explicit = props.period ?? mapPeriod;
  const shown = explicit ?? (periods.data ? latestPeriod(periods.data) : undefined);
  // While the periods are unknown, a projection counts as projected (the kind rule, projected.ts).
  const projected = isProjectedFor(periods.data, explicit, record.data?.kind === "projection");
  const areas = useProjectionAreas(
    geo.geometry && shown !== undefined && !geo.problem
      ? { dataset, scenario, baseline: baselinePeriod, shown }
      : null,
  );

  const failure: GeoError | undefined =
    geo.problem ??
    (record.status === "error" ? record.error : undefined) ??
    (tiles.status === "error" ? tiles.error : undefined) ??
    (areas.status === "error" ? areas.error : undefined) ??
    (periods.status === "error" && shown === undefined ? periods.error : undefined);

  const built = useMemo((): { bundle?: ChangeBundle; problem?: GeoError; version: string } => {
    if (failure || !geo.geometry || !tiles.data || !areas.data || shown === undefined) {
      return { version: "pending" };
    }
    try {
      const bundle = buildChangeBundle({
        id,
        geometry: geo.geometry,
        tilejson: tiles.data,
        areas: areas.data,
        measure,
        projected,
      });
      return { bundle, version: `change-${++serial}` };
    } catch (e) {
      return { problem: e instanceof GeoError ? e : new GeoError("invalid_props", String(e)), version: "pending" };
    }
  }, [failure, geo.geometry, tiles.data, areas.data, shown, id, measure, projected]);

  const bundle = built.bundle;
  const status: LayerStatus = failure
    ? { status: "error", component: COMPONENT, dataset, error: { code: failure.code, message: failure.message, httpStatus: failure.status } }
    : built.problem
      ? { status: "error", component: COMPONENT, dataset, error: { code: built.problem.code, message: built.problem.message } }
      : bundle
        ? { status: "ready", component: COMPONENT, dataset }
        : { status: "loading", component: COMPONENT, dataset };
  useReportLayerStatus(id, status);

  const meta: (LegendMeta & LayerProjectedMeta) | undefined = bundle ? { kind: "vector", scale: bundle.scale, projected } : undefined;
  const latest = useRef({ bundle, projected });
  latest.current = { bundle, projected };
  useRegisterLayer({
    id,
    kind: "maplibre",
    order: props.order,
    version: built.version,
    meta,
    style: { visible: props.visible, opacity: props.opacity, minZoom: props.minZoom, maxZoom: props.maxZoom, beforeLabels: props.beforeLabels },
    create: () => latest.current.bundle ?? { sources: {}, layers: [] },
  });

  useHover(map, id, () => latest.current);
  return null;
}

/** A tooltip with the area's name and its signed change, with "projected" when the values are. */
function useHover(map: maplibregl.Map | null, id: string, state: () => { bundle?: ChangeBundle; projected: boolean }): void {
  useEffect(() => {
    if (!map) return;
    const fill = `${id}-fill`;
    let popup: maplibregl.Popup | undefined;
    const clear = () => {
      popup?.remove();
      popup = undefined;
    };
    const onMove = (e: maplibregl.MapLayerMouseEvent) => {
      const feature = e.features?.[0];
      const { bundle, projected } = state();
      if (!feature || !bundle) return;
      const change = bundle.changes.get(String(feature.properties?.[bundle.key]));
      if (change === undefined) return;
      const name = feature.properties?.[bundle.label];
      popup ??= new maplibregl.Popup({ closeButton: false, closeOnClick: false, offset: 8 });
      popup
        .setLngLat(e.lngLat)
        .setDOMContent(tooltip(name, change, bundle.scale, projected, bundle.units))
        .addTo(map);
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
