import { useMemo } from "react";
import { H3HexagonLayer } from "@deck.gl/geo-layers";
import { GeoError, QUERY_ERROR_MESSAGES } from "./errors";
import { HEX_RESOLUTION_DEFAULT, hexSql, type HexAggregation } from "./hex-sql";
import { useQuery } from "./hooks";
import { useRegisterLayer, useReportLayerStatus, type LayerOptions, type LayerStatus } from "./layer-registry";

export interface HexLayerProps extends LayerOptions {
  /** Layer ID, unique within the map. */
  id: string;
  /** Dataset ID of a file dataset with a WGS84 `geometry` point column. Use this or `query`, not both. */
  dataset?: string;
  /** Read-only SELECT that returns a WGS84 `geometry` point column. Use this or `dataset`, not both. */
  query?: string;
  /** H3 resolution, 4 to 10. Default 8. */
  resolution?: number;
  /** Column to aggregate, or `count` for the number of points. */
  metric?: string;
  /** How points in a cell combine: count, sum, mean or max. */
  aggregation?: HexAggregation;
}

/** One aggregated cell, as the server returns it: the H3 index as text and its value. */
export interface HexCell {
  h3: string;
  value: number;
}

/** Sequential orange ramp from the HexLayer mockup, light to dark. */
export const HEX_RAMP = ["#fde8d4", "#f8c49a", "#f09a5f", "#dd6b2e", "#a9451a"] as const;
const COMPONENT = "HexLayer";
const ROW_LIMIT_HINT = "The result has more cells than the row limit allows. Choose a lower resolution (fewer, larger cells) or filter the points.";

/**
 * Reads the `h3` and `value` columns of an aggregation result. Null values stay NaN (missing, not
 * zero). A missing column is an error, not an empty map.
 */
export function decodeHexCells(columns: Record<string, ArrayLike<unknown>>): HexCell[] {
  const h3 = columns.h3;
  const value = columns.value;
  if (!h3 || !value) throw new GeoError("invalid_response", "The aggregation did not return h3 and value columns");
  // A Decimal column decodes to several 32-bit words per row; reading it as one number per row
  // would draw wrong values, so refuse it.
  if (value.length !== h3.length) {
    throw new GeoError("invalid_response", "The aggregation value column is not one number per cell (Decimal values are not supported)");
  }
  const cells: HexCell[] = [];
  for (let i = 0; i < h3.length; i++) {
    const v = value[i];
    cells.push({ h3: String(h3[i]), value: v === null || v === undefined ? NaN : Number(v) });
  }
  return cells;
}

/** Index into HEX_RAMP for a value, with five equal-width classes over the data's range. */
export function rampIndex(v: number, domain: [number, number]): number {
  if (Number.isNaN(v)) return -1;
  const [lo, hi] = domain;
  if (!(hi > lo)) return 2;
  return Math.min(HEX_RAMP.length - 1, Math.max(0, Math.floor(((v - lo) / (hi - lo)) * HEX_RAMP.length)));
}

function hexToRgb(hex: string): [number, number, number] {
  const v = parseInt(hex.slice(1), 16);
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
}
const RAMP_RGB = HEX_RAMP.map(hexToRgb);
const MISSING: [number, number, number, number] = [156, 163, 175, 255];
const CELL_ALPHA = 200;

/** The lower edge of each class, for the legend ticks. */
function tickLabels(domain: [number, number]): string[] {
  const [lo, hi] = domain;
  return HEX_RAMP.map((_, k) => {
    const v = lo + (k * (hi - lo)) / HEX_RAMP.length;
    return Number.isInteger(v) || Math.abs(v) >= 100 ? Math.round(v).toLocaleString("en-GB") : v.toPrecision(3);
  });
}

function legendTitle(aggregation: HexAggregation, metric: string): string {
  if (aggregation === "count") return "Points per cell";
  return `${aggregation === "mean" ? "Mean" : aggregation === "sum" ? "Sum" : "Max"} of ${metric} per cell`;
}

/** Aggregated points in H3 cells, from a dataset or a query. The server counts; the browser only draws. */
export function HexLayer(props: HexLayerProps) {
  const { id, dataset, query, metric = "count", aggregation = "count" } = props;
  const resolution = props.resolution ?? HEX_RESOLUTION_DEFAULT;

  let source: { sql: string; datasets: string[] | undefined } | undefined;
  let sourceError: GeoError | undefined;
  try {
    source = hexSql({ dataset, query, resolution, metric, aggregation });
  } catch (e) {
    sourceError = e as GeoError;
  }

  const state = useQuery(source?.sql ?? null, source?.datasets ?? []);
  const result = state.status === "success" ? state.data : undefined;
  const overLimit = result !== undefined && !("columns" in result);
  let cells: HexCell[] | undefined;
  let decodeError: GeoError | undefined;
  if (result && "columns" in result) {
    try {
      cells = decodeHexCells(result.columns);
    } catch (e) {
      decodeError = e as GeoError;
    }
  }

  const status: LayerStatus = sourceError
    ? { status: "error", component: COMPONENT, dataset, error: { code: sourceError.code, message: sourceError.message } }
    : decodeError
      ? { status: "error", component: COMPONENT, dataset, error: { code: decodeError.code, message: decodeError.message } }
      : overLimit
        ? { status: "error", component: COMPONENT, dataset, error: { code: "row_limit", message: ROW_LIMIT_HINT } }
        : state.status === "error"
          ? {
              status: "error",
              component: COMPONENT,
              dataset,
              error: { code: state.error!.code, message: QUERY_ERROR_MESSAGES[state.error!.code] ?? state.error!.message, httpStatus: state.error!.status },
            }
          : state.status === "success"
            ? { status: "ready", component: COMPONENT, dataset }
            : { status: "loading", component: COMPONENT, dataset };
  useReportLayerStatus(id, status);

  const domain = useMemo((): [number, number] => {
    let lo = Infinity;
    let hi = -Infinity;
    for (const c of cells ?? []) {
      if (Number.isNaN(c.value)) continue;
      if (c.value < lo) lo = c.value;
      if (c.value > hi) hi = c.value;
    }
    return lo <= hi ? [lo, hi] : [0, 0];
  }, [cells]);

  useRegisterLayer(
    {
      id,
      kind: "deck",
      order: props.order,
      style: { visible: props.visible, opacity: props.opacity, minZoom: props.minZoom, maxZoom: props.maxZoom, beforeLabels: props.beforeLabels },
      create: ({ beforeId, visible, opacity }) => {
        // A variable, not an inline literal: `beforeId` is the shared-stack prop PointLayer passes too.
        const deckProps = {
          id,
          beforeId,
          data: cells ?? [],
          visible,
          opacity,
          pickable: false,
          filled: true,
          stroked: true,
          getHexagon: (d: HexCell) => d.h3,
          getFillColor: (d: HexCell) => {
            const k = rampIndex(d.value, domain);
            if (k < 0) return MISSING;
            const [r, g, b] = RAMP_RGB[k]!;
            return [r, g, b, CELL_ALPHA] as [number, number, number, number];
          },
          getLineColor: [255, 255, 255, 255] as [number, number, number, number],
          lineWidthUnits: "pixels" as const,
          getLineWidth: 1,
        };
        return new H3HexagonLayer<HexCell>(deckProps);
      },
    },
    [cells, domain],
  );

  if (!cells || cells.length === 0 || state.status !== "success") return null;
  return <HexLegend title={legendTitle(aggregation, metric)} domain={domain} resolution={resolution} />;
}

/** Five colour classes with tick labels and the resolution, per the HexLayer mockup. */
export function HexLegend({ title, domain, resolution }: { title: string; domain: [number, number]; resolution: number }) {
  const ticks = tickLabels(domain);
  return (
    <div
      aria-label={`Legend: ${title}`}
      style={{
        position: "absolute",
        left: 16,
        bottom: 16,
        zIndex: 2,
        background: "#fff",
        border: "1px solid #e5e7eb",
        borderRadius: 8,
        padding: "8px 12px",
        fontSize: 12,
        color: "#374151",
        minWidth: 220,
      }}
    >
      <div style={{ display: "flex", justifyContent: "space-between", fontWeight: 600, color: "#111827", marginBottom: 6 }}>
        <span>{title}</span>
        <span style={{ fontWeight: 400 }}>{`H3 resolution ${resolution}`}</span>
      </div>
      <div style={{ display: "flex" }}>
        {HEX_RAMP.map((c) => (
          <span key={c} style={{ flex: 1, height: 10, background: c }} />
        ))}
      </div>
      <div style={{ display: "flex", justifyContent: "space-between", marginTop: 4 }}>
        {ticks.map((t, k) => (
          <span key={k}>{t}</span>
        ))}
      </div>
    </div>
  );
}
