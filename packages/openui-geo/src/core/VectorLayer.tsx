// VectorLayer: colours a vector dataset by a column, drawn from geo-server's vector tiles.
// The props arrive here already checked by the OpenUI schema; this file checks them again against
// the tiles. The dataset is an ID (rule 1): this file never sees coordinates.
import { useEffect, useRef, useState } from "react";
import * as maplibregl from "maplibre-gl";
import { GeoError } from "./errors";
import type { BoundaryEntry, DatasetRecord, Row } from "./api-types";
import { useBoundaries, useDataset, useLevelRows, useProjectionPeriods, useTileJson, type AsyncState, type LevelRowsInput } from "./hooks";
import {
  colorByCodeExpression,
  levelIndexAt,
  opacityExpression,
  planLevels,
  planSingleLevel,
  rowPasses,
  type LevelInfo,
  type LevelPlan,
} from "./levels";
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
  /**
   * Boundary IDs, coarse to fine (OUG-32). Zoom switches between them. `dataset` is then the data at
   * the finest level, keyed to it; each coarser level is a roll-up of it by parent links.
   */
  levels?: string[];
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
  /** With `levels`: the title of the level on show now, such as "Wards". MapLegend shows it. */
  levelTitle?: string;
  /** With `levels`: true when the level on show is a roll-up of the finest dataset. */
  rolledUp?: boolean;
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

/**
 * A VectorLayer. With `levels` it draws each boundary of the chain and switches between them by zoom
 * (see LevelsVectorLayer). Without `levels` it draws one dataset from its tiles, except a keyed table
 * (a spatial-join output, OUG-43): that is drawn on its boundary's tiles as one level.
 */
export function VectorLayer(callerProps: VectorLayerProps) {
  if (callerProps.levels !== undefined) return <LevelsVectorLayer {...callerProps} levels={callerProps.levels} />;
  return <InferredVectorLayer {...callerProps} />;
}

/** The boundary a keyed table is joined to, or undefined for any other dataset. */
export function keyedTableBoundary(dataset: DatasetRecord | undefined): string | undefined {
  if (dataset?.kind !== "table") return undefined;
  const boundary = (dataset.geometry_ref as { boundary?: unknown } | null | undefined)?.boundary;
  return typeof boundary === "string" ? boundary : undefined;
}

/**
 * Chooses how a VectorLayer without `levels` is drawn. The dataset is read first and handed to
 * DatasetVectorLayer, which registers the layer from the first render. A keyed table switches to one
 * level on its boundary's tiles: the join output has no tiles of its own, so DatasetVectorLayer never
 * asks for them (see the tile gate there). The switch unregisters and registers the same ID in one
 * commit, and the registry keeps the layer's stack place across that (see LayerRegistry.register).
 */
function InferredVectorLayer(callerProps: VectorLayerProps) {
  const dataset = useDataset(callerProps.dataset);
  const boundary = keyedTableBoundary(dataset.data);
  if (boundary !== undefined) {
    return <LevelsVectorLayer {...callerProps} levels={[boundary]} singleLevel />;
  }
  return <DatasetVectorLayer {...callerProps} record={dataset} />;
}

/**
 * `record` is the dataset as InferredVectorLayer read it. Its TileJSON is asked for only once the
 * dataset is known and is not a keyed table, so no tile request is made while the kind is unknown.
 */
function DatasetVectorLayer(callerProps: VectorLayerProps & { record: AsyncState<DatasetRecord> }) {
  const map = useGeoMap();
  const { record: dataset } = callerProps;
  const tiles = useTileJson(dataset.status === "success" ? callerProps.dataset : null);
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

/**
 * The levels of a layer, checked against the catalog and the dataset: every ID is a boundary the
 * host can read, the dataset is keyed to the finest level, and the chain is valid (see planLevels).
 * Throws GeoError `invalid_props` otherwise.
 */
export function planLevelsFor(
  p: VectorLayerProps,
  catalog: readonly BoundaryEntry[],
  dataset: DatasetRecord,
  singleLevel = false,
): LevelPlan[] {
  const ids = p.levels ?? [];
  if (p.extraFilter) {
    throw new GeoError("invalid_props", "A scenario or period filter cannot be combined with levels yet. Use one or the other.");
  }
  if (dataset.kind === "projection") {
    throw new GeoError("invalid_props", "Projected data cannot be drawn with levels yet. Draw the projection as one level.");
  }
  const infos: LevelInfo[] = ids.map((id) => {
    const b = catalog.find((c) => c.id === id);
    if (!b) throw new GeoError("invalid_props", `${id} is not a boundary you can read.`);
    return {
      id: b.id,
      minZoom: b.min_zoom,
      maxZoom: b.max_zoom,
      codeField: b.code_field,
      nameField: b.name_field,
      title: b.level_title,
      vintage: b.vintage,
      parent: b.parent,
    };
  });
  const finest = ids[ids.length - 1];
  const keyed = (dataset.geometry_ref as { boundary?: unknown } | null | undefined)?.boundary;
  if (keyed !== finest) {
    throw new GeoError(
      "invalid_props",
      `The dataset is keyed to ${typeof keyed === "string" ? keyed : "no boundary"}, not to the finest level ${finest}.`,
    );
  }
  return singleLevel ? [planSingleLevel(infos[0]!)] : planLevels(infos);
}

/**
 * The MapLibre source and layers of a levels VectorLayer: one boundary source per level, each with
 * a fill, an outline and a highlight. A level's opacity is its cross-fade (levels.ts); its colours
 * come from the rows of that level, joined on its code field. Throws GeoError `invalid_props` when a
 * level's tiles lack its code column, and `row_limit` when a level has too many areas.
 */
export function buildLevelsBundle(
  p: VectorLayerProps,
  plans: readonly LevelPlan[],
  tiles: readonly TileJson[],
  rows: readonly Row[][],
): VectorBundle {
  let scale: Scale;
  try {
    scale = scaleFor(p);
  } catch (e) {
    throw new GeoError("invalid_props", e instanceof Error ? e.message : String(e));
  }
  const values = levelValues(p, plans, rows);
  const sources: Record<string, TileSourceSpec> = {};
  const layers: maplibregl.LayerSpecification[] = [];
  plans.forEach((plan, k) => {
    const tilejson = tiles[k]!;
    const info = tileLayerInfo(tilejson);
    const problem = missingColumn(info, [plan.codeField]);
    if (problem) throw new GeoError("invalid_props", problem);

    const id = `${p.id}-L${k}`;
    const opacity = opacityExpression(plan) as maplibregl.ExpressionSpecification;
    const common = {
      source: id,
      "source-layer": info.sourceLayer,
      minzoom: plan.minzoom,
      ...(plan.maxzoom !== undefined ? { maxzoom: plan.maxzoom } : {}),
    };
    sources[id] = toSource(tilejson);
    layers.push(
      {
        id: `${id}-fill`,
        type: "fill",
        ...common,
        paint: {
          "fill-color": colorByCodeExpression(plan.codeField, values[k]!, scale) as maplibregl.ExpressionSpecification,
          "fill-opacity": opacity,
        },
      },
      {
        id: `${id}-line`,
        type: "line",
        ...common,
        paint: { ...OBSERVED_LINE_PAINT, "line-opacity": opacity },
      },
      {
        id: `${id}-highlight`,
        type: "line",
        ...common,
        filter: NO_MATCH as maplibregl.FilterSpecification,
        paint: { "line-color": "#111827", "line-width": 2.5, "line-opacity": opacity },
      },
    );
  });
  return { sources, layers, scale };
}

/** The per-level values of a levels layer, by code, after the filter (the same map buildLevelsBundle colours by). */
export function levelValues(p: VectorLayerProps, plans: readonly LevelPlan[], rows: readonly Row[][]): Map<string, unknown>[] {
  return plans.map((plan, k) => {
    const values = new Map<string, unknown>();
    for (const row of rows[k] ?? []) {
      const code = row[plan.codeField];
      if (code === undefined || code === null || !rowPasses(p.filter, row)) continue;
      values.set(String(code), row[p.colorBy]);
    }
    return values;
  });
}

/**
 * `singleLevel` is set only by the inferred path (a keyed table): one level, drawn at full opacity,
 * with no level title or roll-up in its legend meta. Explicit `levels` always take 2 to 4 levels.
 */
function LevelsVectorLayer(callerProps: VectorLayerProps & { levels: string[]; singleLevel?: boolean }) {
  const map = useGeoMap();
  const ids = callerProps.levels;
  const dataset = useDataset(callerProps.dataset);
  const catalog = useBoundaries();
  // One TileJSON per level, and none for the dataset: the finest level draws its own boundary tiles
  // too, because a file dataset has no tiles (rule 1 and the plan's Decisions).
  const levelTiles = [useTileJson(ids[0]), useTileJson(ids[1]), useTileJson(ids[2]), useTileJson(ids[3])];

  let plans: LevelPlan[] | undefined;
  let problem: GeoError | undefined;
  if (catalog.data && dataset.data) {
    try {
      plans = planLevelsFor(callerProps, catalog.data, dataset.data, callerProps.singleLevel);
    } catch (e) {
      problem = e instanceof GeoError ? e : new GeoError("invalid_props", String(e));
    }
  }

  const finest = ids[ids.length - 1]!;
  const rowsInput: LevelRowsInput | null =
    plans && !problem
      ? {
          dataset: callerProps.dataset,
          from: finest,
          levels: plans.map((p) => ({ id: p.id, codeField: p.codeField, coarse: p.coarse })),
          column: callerProps.colorBy,
          filterColumn: callerProps.filter?.column,
        }
      : null;
  const rows = useLevelRows(rowsInput);

  const tileData = levelTiles.slice(0, ids.length).map((t) => t.data);
  const tilesReady = tileData.every((t): t is TileJson => t !== undefined);
  const tileError = levelTiles.slice(0, ids.length).find((t) => t.status === "error")?.error;

  // The level on show follows the zoom, on zoomend (see the MapLegend title).
  const [zoom, setZoom] = useState<number | undefined>(undefined);
  useEffect(() => {
    if (!map) return;
    const read = () => setZoom(map.getZoom());
    read();
    map.on("zoomend", read);
    return () => {
      map.off("zoomend", read);
    };
  }, [map]);
  const shown = plans ? levelIndexAt(plans, zoom ?? map?.getZoom?.() ?? 0) : 0;

  let bundle: VectorBundle | undefined;
  if (plans && !problem && tilesReady && rows.data) {
    try {
      bundle = buildLevelsBundle(callerProps, plans, tileData as TileJson[], rows.data);
    } catch (e) {
      problem = e instanceof GeoError ? e : new GeoError("invalid_props", String(e));
    }
  }

  const failed =
    problem ??
    (dataset.status === "error" ? dataset.error : catalog.status === "error" ? catalog.error : tileError ?? (rows.status === "error" ? rows.error : undefined));
  const status: LayerStatus = failed
    ? {
        status: "error",
        component: "VectorLayer",
        dataset: callerProps.dataset,
        error: { code: failed.code, message: failed.message, httpStatus: failed.status },
      }
    : bundle
      ? { status: "ready", component: "VectorLayer", dataset: callerProps.dataset }
      : { status: "loading", component: "VectorLayer", dataset: callerProps.dataset };
  useReportLayerStatus(callerProps.id, status);

  // The props and the TileJSON URLs decide what is drawn. The rows follow from the props (the
  // dataset, the levels, the column and the filter column), so they need no key of their own.
  const version = bundle
    ? JSON.stringify([callerProps.colorBy, callerProps.scale, callerProps.breaks, callerProps.classes, callerProps.categories, callerProps.filter, ids, tileData.map((t) => t?.tiles)])
    : "pending";
  const current = plans?.[shown];
  const meta: VectorLayerMeta | undefined = bundle && current
    ? {
        kind: "vector",
        colorBy: callerProps.colorBy,
        scale: bundle.scale,
        projected: false,
        // A single level keeps the layer's own title in the legend (MapLegend shows `title` without these).
        ...(callerProps.singleLevel ? {} : { levelTitle: current.title, rolledUp: current.coarse }),
      }
    : undefined;

  const latest = useRef({ bundle, props: callerProps, plans, rows: rows.data, shown });
  latest.current = { bundle, props: callerProps, plans, rows: rows.data, shown };

  useRegisterLayer({
    id: callerProps.id,
    kind: "maplibre",
    order: callerProps.order,
    version,
    meta,
    style: {
      visible: callerProps.visible,
      opacity: callerProps.opacity,
      minZoom: callerProps.minZoom,
      maxZoom: callerProps.maxZoom,
      beforeLabels: callerProps.beforeLabels,
    },
    create: () => latest.current.bundle ?? NO_LAYERS,
  });

  useLevelHover(map, callerProps.id, () => latest.current);
  return null;
}

interface LevelsHoverState {
  bundle: VectorBundle | undefined;
  props: VectorLayerProps;
  plans: LevelPlan[] | undefined;
  rows: Row[][] | undefined;
  shown: number;
}

/**
 * Highlights the hovered area of the level on show, and gives its tooltip: the level's name (or the
 * level title when the catalog has no name field), and the value from the rows. Hovers of levels
 * that are faded out are ignored, so one area gets one tooltip.
 */
function useLevelHover(map: maplibregl.Map | null, id: string, state: () => LevelsHoverState): void {
  useEffect(() => {
    if (!map) return;
    let popup: maplibregl.Popup | undefined;
    const levelCount = () => state().plans?.length ?? 0;
    const highlightIds = (k: number) => `${id}-L${k}-highlight`;
    const clear = () => {
      for (let k = 0; k < 4; k++) {
        const layer = highlightIds(k);
        if (map.getLayer(layer)) map.setFilter(layer, NO_MATCH as maplibregl.FilterSpecification);
      }
      popup?.remove();
      popup = undefined;
    };
    const handlers: [string, (e: maplibregl.MapLayerMouseEvent) => void][] = [];
    for (let k = 0; k < 4; k++) {
      const fill = `${id}-L${k}-fill`;
      const onMove = (e: maplibregl.MapLayerMouseEvent) => {
        const s = state();
        const plan = s.plans?.[k];
        const feature = e.features?.[0];
        if (!plan || !feature || !s.bundle || s.shown !== k) return;
        const code = feature.properties?.[plan.codeField];
        if (code === undefined || code === null) return;
        for (let j = 0; j < levelCount(); j++) {
          const layer = highlightIds(j);
          if (map.getLayer(layer)) {
            map.setFilter(layer, (j === k ? ["==", ["get", plan.codeField], code] : NO_MATCH) as maplibregl.FilterSpecification);
          }
        }
        const value = levelValues(s.props, s.plans!, s.rows ?? [])[k]?.get(String(code));
        const name = plan.nameField ? feature.properties?.[plan.nameField] : plan.title;
        popup ??= new maplibregl.Popup({ closeButton: false, closeOnClick: false, offset: 8 });
        popup.setLngLat(e.lngLat).setDOMContent(tooltip(name, value, s.bundle.scale, false)).addTo(map);
      };
      handlers.push([fill, onMove]);
      map.on("mousemove", fill, onMove);
    }
    for (let k = 0; k < 4; k++) map.on("mouseleave", `${id}-L${k}-fill`, clear);
    return () => {
      for (const [fill, fn] of handlers) map.off("mousemove", fill, fn);
      for (let k = 0; k < 4; k++) map.off("mouseleave", `${id}-L${k}-fill`, clear);
      clear();
    };
  }, [map, id]);
}
