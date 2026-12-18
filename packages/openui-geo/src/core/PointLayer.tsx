import { useMemo, useState, type CSSProperties } from "react";
import { ScatterplotLayer, type ScatterplotLayerProps } from "@deck.gl/layers";
import type { PointData } from "./arrow";
import { GeoError } from "./errors";
import { usePointQuery } from "./hooks";
import { useRegisterLayer, useReportLayerStatus, type LayerOptions, type LayerStatus } from "./layer-registry";
import { datasetSql } from "./query-contract";
import { SizeLegend } from "./SizeLegend";
import { buildPointAttributes, DEFAULT_RADIUS_RANGE, type PointAttributes } from "./point-data";

export interface PointLayerProps extends LayerOptions {
  /** Layer ID, unique within the map. */
  id: string;
  /** Dataset ID such as `ds_stages_sample`. Use this or `query`, not both. */
  dataset?: string;
  /** Read-only SQL over dataset tables. Use this or `dataset`, not both. */
  query?: string;
  /** Numeric column that sets each point's radius. */
  radiusBy?: string;
  /** Smallest and largest radius in pixels. */
  radiusRange?: [number, number];
  /** Column that sets each point's colour: a number ramp, or categories for text. */
  colorBy?: string;
  /** Columns shown in the tooltip on hover. The first one is the heading. */
  tooltip?: string[];
}

const COMPONENT = "PointLayer";

/** Where the points come from: a dataset (its SQL and ID) or a raw query. Exactly one. */
export function pointSource(
  dataset: string | undefined,
  query: string | undefined,
): { sql: string; datasets: string[] | undefined } {
  if ((dataset === undefined) === (query === undefined)) {
    throw new GeoError("invalid_props", "PointLayer needs exactly one of dataset or query");
  }
  if (dataset !== undefined) return { sql: datasetSql(dataset), datasets: [dataset] };
  return { sql: query as string, datasets: undefined };
}

/** Columns the layer reads. Missing ones are reported, not drawn as empty values. */
function missingColumns(pd: PointData, names: string[]): string[] {
  return names.filter((n) => !pd.table.getChild(n));
}

/**
 * A map layer of points sized and coloured by columns. Reads WKB points and numeric columns from
 * the Arrow result in binary form (no per-row objects) and draws a deck.gl ScatterplotLayer.
 * Controls and tooltips never call the model.
 */
export function PointLayer(props: PointLayerProps) {
  const { id, dataset, query, radiusBy, colorBy, tooltip = [] } = props;
  const radiusRange = (props.radiusRange ?? DEFAULT_RADIUS_RANGE) as [number, number];
  const [hover, setHover] = useState<{ index: number; x: number; y: number } | null>(null);

  let source: { sql: string; datasets: string[] | undefined } | undefined;
  let sourceError: GeoError | undefined;
  try {
    source = pointSource(dataset, query);
  } catch (e) {
    sourceError = e as GeoError;
  }

  const numeric = [radiusBy, colorBy].filter((c): c is string => c !== undefined);
  const state = usePointQuery(source?.sql ?? null, source?.datasets, numeric);
  const pd = state.status === "success" ? state.data : undefined;
  const missing = pd ? missingColumns(pd, [...numeric, ...tooltip]) : [];

  const status: LayerStatus = sourceError
    ? { status: "error", component: COMPONENT, dataset, error: { code: sourceError.code, message: sourceError.message } }
    : missing.length > 0
      ? {
          status: "error",
          component: COMPONENT,
          dataset,
          error: { code: "invalid_props", message: `Column not in the result: ${missing.join(", ")}` },
        }
      : state.status === "error"
        ? {
            status: "error",
            component: COMPONENT,
            dataset,
            error: { code: state.error!.code, message: state.error!.message, httpStatus: state.error!.status },
          }
        : state.status === "success"
          ? { status: "ready", component: COMPONENT, dataset }
          : { status: "loading", component: COMPONENT, dataset };
  useReportLayerStatus(id, status);

  const attrs: PointAttributes | undefined = useMemo(
    () => (pd && missing.length === 0 ? buildPointAttributes(pd, { radiusBy, radiusRange, colorBy }) : undefined),
    [pd, radiusBy, radiusRange[0], radiusRange[1], colorBy, missing.length],
  );

  // The deck data is memoised on the attributes, so a toggle or fade passes the same object and
  // deck does not process the attributes again.
  const data = useMemo(
    (): ScatterplotLayerProps<unknown>["data"] =>
      attrs
        ? {
            length: attrs.length,
            attributes: {
              getPosition: { value: attrs.positions, size: 2 },
              getRadius: { value: attrs.radii, size: 1 },
              getFillColor: { value: attrs.colors, size: 4 },
            },
          }
        : { length: 0, attributes: {} },
    [attrs],
  );

  const pickable = tooltip.length > 0;
  useRegisterLayer(
    {
      id,
      kind: "deck",
      order: props.order,
      style: { visible: props.visible, opacity: props.opacity, minZoom: props.minZoom, maxZoom: props.maxZoom, beforeLabels: props.beforeLabels },
      // `beforeId` puts the deck layer in the shared stack (interleaved mode); without it deck draws
      // on top of every MapLibre layer.
      create: ({ beforeId, visible, opacity }) =>
        new ScatterplotLayer({
          id,
          beforeId,
          data,
          visible,
          opacity,
          radiusUnits: "pixels",
          stroked: true,
          lineWidthUnits: "pixels",
          getLineWidth: 1,
          getLineColor: [255, 255, 255, 255],
          pickable,
          onHover: (info: { index: number; x: number; y: number }) =>
            setHover(info.index >= 0 ? { index: info.index, x: info.x, y: info.y } : null),
        }),
    },
    [attrs, data, pickable],
  );

  const tooltipRows = hover && pd && tooltip.length > 0 ? readTooltip(pd, hover.index, tooltip) : undefined;
  return (
    <>
      {tooltipRows && (
        <div role="tooltip" style={tooltipStyle(hover!.x, hover!.y)}>
          <div style={{ fontWeight: 600 }}>{tooltipRows[0]?.value}</div>
          {tooltipRows.slice(1).map((r) => (
            <div key={r.name}>
              {r.name}: {r.value}
            </div>
          ))}
        </div>
      )}
      {radiusBy && attrs?.radiusDomain && <SizeLegend title={radiusBy} domain={attrs.radiusDomain} range={radiusRange} />}
    </>
  );
}

/** Tooltip values for one point, read from the Arrow vectors for that row only. */
function readTooltip(pd: PointData, index: number, columns: string[]): { name: string; value: string }[] {
  const row = pd.rowIndex[index];
  if (row === undefined) return [];
  return columns.map((name) => {
    const v = pd.table.getChild(name)?.get(row);
    return { name, value: v === null || v === undefined ? "No value" : String(v) };
  });
}

const tooltipStyle = (x: number, y: number): CSSProperties => ({
  position: "absolute",
  left: x + 12,
  top: y + 12,
  zIndex: 3,
  background: "#111827",
  color: "#ffffff",
  fontSize: 11,
  lineHeight: 1.4,
  padding: "6px 9px",
  borderRadius: 6,
  pointerEvents: "none",
});
