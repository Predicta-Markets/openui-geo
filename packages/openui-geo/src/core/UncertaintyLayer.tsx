// UncertaintyLayer: shows where a projection's low-to-high range is wide. Each area's relative width
// (high − low) / |value| is compared with a threshold; wide areas are hatched, or (fade) faded in
// proportion to their width. It follows the map's period and scenario, like ChangeLayer. The dataset
// is a projection ID (rule 1), the ranges come from one read-only query (rule 3), and the areas come
// from the boundary tiles. Controls never call the model (rule 6).
import { useEffect, useMemo, useRef } from "react";
import type * as maplibregl from "maplibre-gl";
import { GeoError } from "./errors";
import { useDataset, useProjectionPeriods, useProjectionRanges, useTileJson } from "./hooks";
import { useGeoMap, usePeriod, useRegisterLayer, useReportLayerStatus, useScenario, type LayerOptions, type LayerStatus } from "./layer-registry";
import { DEFAULT_SCENARIO, DEFAULT_HIGH_FIELD, DEFAULT_LOW_FIELD, checkIdentifier, geometryRefOf, type GeometryRef } from "./projection-adapter";
import { latestPeriod, periodYear } from "./projected";
import {
  HATCH_IMAGE_ID,
  buildUncertaintyBundle,
  hatchImage,
  type UncertaintyBundle,
  type UncertaintyMeta,
  type UncertaintyStyle,
} from "./uncertainty";

export interface UncertaintyLayerProps extends LayerOptions {
  /** Layer id, unique on the map. MapLegend refers to the layer by it. */
  id: string;
  /** A projection ID (`proj_`). */
  dataset: string;
  /** The column holding each area's low bound. Default `low`. */
  lowField?: string;
  /** The column holding each area's high bound. Default `high`. */
  highField?: string;
  /** hatch: diagonal lines over the wide areas. fade: the wide areas fade out in proportion to their width. Default hatch. */
  style?: UncertaintyStyle;
  /**
   * The relative width, (high − low) / |value|, above which an area counts as wide. An area is wide when
   * its width is strictly above the threshold. Default: the upper quartile (75th percentile, linear
   * interpolation) of the relative widths of the areas that have a range.
   */
  threshold?: number;
  /** The period shown. Default: the map's period (a TimeSlider sets it), else the latest period. */
  period?: number;
  /** The scenario to read. Default: the map's scenario, else `baseline`. */
  scenario?: string;
}

const COMPONENT = "UncertaintyLayer";

/** Which boundary set a projection joins to, or why it cannot be read. */
function geometryFor(record: { kind: string } | undefined, dataset: string): { geometry?: GeometryRef; problem?: GeoError } {
  if (!record) return {};
  if (record.kind !== "projection") {
    return { problem: new GeoError("invalid_props", `"${dataset}" is not a projection, so it cannot be an UncertaintyLayer.`) };
  }
  try {
    return { geometry: geometryRefOf(record as Parameters<typeof geometryRefOf>[0]) };
  } catch (e) {
    return { problem: e instanceof GeoError ? e : new GeoError("invalid_response", String(e)) };
  }
}

/**
 * Adds the hatch image to the map if it is not there. Before the style has loaded, MapLibre throws;
 * the style.load listener adds it then, so the error is not raised further.
 */
export function ensureHatchImage(map: maplibregl.Map): void {
  try {
    if (!map.hasImage(HATCH_IMAGE_ID)) map.addImage(HATCH_IMAGE_ID, hatchImage());
  } catch {
    // The style is not loaded yet. style.load adds the image once it is.
  }
}

/**
 * Keeps the hatch image on the map. A style change drops the images, so the image is added again on
 * every style load, and when a layer asks for it while it is missing.
 */
export function watchHatchImage(map: maplibregl.Map): () => void {
  const onMissing = (e: { id: string }) => {
    if (e.id === HATCH_IMAGE_ID) ensureHatchImage(map);
  };
  const onStyle = () => ensureHatchImage(map);
  ensureHatchImage(map);
  map.on("styleimagemissing", onMissing);
  map.on("style.load", onStyle);
  return () => {
    map.off("styleimagemissing", onMissing);
    map.off("style.load", onStyle);
  };
}

let serial = 0;

export function UncertaintyLayer(props: UncertaintyLayerProps) {
  const map = useGeoMap();
  const { id, dataset } = props;
  const style: UncertaintyStyle = props.style ?? "hatch";
  // The period and scenario the map's TimeSlider and ScenarioControl set for this dataset; an
  // explicit prop wins. A period that is not a whole year (see periodYear) is ignored.
  const mapPeriod = periodYear(usePeriod(dataset));
  const mapScenario = useScenario();
  const scenario = props.scenario ?? mapScenario ?? DEFAULT_SCENARIO;

  useEffect(() => (map ? watchHatchImage(map) : undefined), [map]);

  const record = useDataset(dataset);
  const geo = useMemo(() => geometryFor(record.data, dataset), [record.data, dataset]);
  const tiles = useTileJson(geo.geometry?.dataset ?? null);
  const periods = useProjectionPeriods(record.data?.kind === "projection" ? dataset : null, scenario);

  // The column names go into SQL, so they are checked here, before any query is made.
  const fields = useMemo((): { low: string; high: string; problem?: GeoError } => {
    try {
      return {
        low: checkIdentifier(props.lowField ?? DEFAULT_LOW_FIELD, "lowField"),
        high: checkIdentifier(props.highField ?? DEFAULT_HIGH_FIELD, "highField"),
      };
    } catch (e) {
      return { low: DEFAULT_LOW_FIELD, high: DEFAULT_HIGH_FIELD, problem: e instanceof GeoError ? e : new GeoError("query_rejected", String(e)) };
    }
  }, [props.lowField, props.highField]);

  // The period shown: the explicit prop, then the map's, then the latest in the projection.
  const explicit = props.period ?? mapPeriod;
  const shown = explicit ?? (periods.data ? latestPeriod(periods.data) : undefined);
  const ranges = useProjectionRanges(
    geo.geometry && shown !== undefined && !geo.problem && !fields.problem
      ? { dataset, scenario, period: shown, lowField: fields.low, highField: fields.high }
      : null,
  );

  const failure: GeoError | undefined =
    geo.problem ??
    fields.problem ??
    (record.status === "error" ? record.error : undefined) ??
    (tiles.status === "error" ? tiles.error : undefined) ??
    (ranges.status === "error" ? ranges.error : undefined) ??
    (periods.status === "error" && shown === undefined ? periods.error : undefined);

  const built = useMemo((): { bundle?: UncertaintyBundle; problem?: GeoError; version: string } => {
    if (failure || !geo.geometry || !tiles.data || !ranges.data || shown === undefined) {
      return { version: "pending" };
    }
    try {
      const bundle = buildUncertaintyBundle({
        id,
        geometry: geo.geometry,
        tilejson: tiles.data,
        ranges: ranges.data,
        style,
        threshold: props.threshold ?? undefined,
      });
      return { bundle, version: `uncertainty-${++serial}` };
    } catch (e) {
      return { problem: e instanceof GeoError ? e : new GeoError("invalid_props", String(e)), version: "pending" };
    }
  }, [failure, geo.geometry, tiles.data, ranges.data, shown, id, style, props.threshold]);

  const bundle = built.bundle;
  // An observed period has no ranges: the layer is ready and draws nothing.
  const status: LayerStatus = failure
    ? { status: "error", component: COMPONENT, dataset, error: { code: failure.code, message: failure.message, httpStatus: failure.status } }
    : built.problem
      ? { status: "error", component: COMPONENT, dataset, error: { code: built.problem.code, message: built.problem.message } }
      : bundle
        ? { status: "ready", component: COMPONENT, dataset }
        : { status: "loading", component: COMPONENT, dataset };
  useReportLayerStatus(id, status);

  // The legend key appears only when the layer has ranges to draw; an empty layer has no meta.
  const meta: UncertaintyMeta | undefined = bundle && bundle.widths.size > 0 ? { kind: "uncertainty", style } : undefined;
  const latest = useRef(bundle);
  latest.current = bundle;
  useRegisterLayer({
    id,
    kind: "maplibre",
    order: props.order,
    version: built.version,
    meta,
    style: { visible: props.visible, opacity: props.opacity, minZoom: props.minZoom, maxZoom: props.maxZoom, beforeLabels: props.beforeLabels },
    create: () => latest.current ?? { sources: {}, layers: [] },
  });
  return null;
}
