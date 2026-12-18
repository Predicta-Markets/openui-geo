// MapLegend: a 212px card at the bottom-right of GeoMap that explains one VectorLayer's colours.
// It reads the layer's scale from the layer registry (`meta`), so it never calls the model or
// the server, and it draws from the same palette as the map fill.
import type { CSSProperties } from "react";
import { useGeoMapLayers, useLayerMeta } from "./layer-registry";
import { ProjectedTag } from "./ProjectedTag";
import { LEGEND_TEXT, LEGEND_TEXT_STRONG, NO_DATA, PROJECTED_OUTLINE } from "./palette";
import type { LayerProjectedMeta } from "./projected";
import { colormapGradient } from "./raster-colormaps";
import type { RasterLayerMeta } from "./RasterLayer";
import { breakLabels, formatValue, type NumericScale, type Scale } from "./scale";

/**
 * What the legend reads from a class-coloured layer's meta (VectorLayer, ChangeLayer): its scale,
 * and whether the values shown are projected. `kind` tells it apart from a RasterLayer's meta.
 */
export interface LegendMeta extends LayerProjectedMeta {
  kind: "vector";
  scale: Scale;
  /** Reserved for the "No data" row; a layer sets it only when it has areas without a value. */
  hasNoData?: boolean;
}

/** The card width in pixels. */
export const LEGEND_WIDTH = 212;
/** Distance from the bottom edge. MapLibre's compact attribution button sits in the same corner (about 24px tall), so the legend clears it. */
export const LEGEND_BOTTOM = 40;
/** The attribution button's height that the legend clears. */
export const ATTRIBUTION_HEIGHT = 24;

export interface MapLegendProps {
  /** Heading of the card. */
  title: string;
  /** The VectorLayer's or RasterLayer's `id`. The card reads that layer's scale, or its range. */
  layer: string;
  /** A short unit such as `%`, shown on the first and last label. Overrides a raster layer's own units. */
  units?: string;
}

const frame: CSSProperties = {
  position: "absolute",
  right: 16,
  bottom: LEGEND_BOTTOM,
  width: LEGEND_WIDTH,
  boxSizing: "border-box",
  zIndex: 2,
  background: "#ffffff",
  border: "1px solid #e5e7eb",
  borderRadius: 10,
  padding: "12px 14px",
  display: "flex",
  flexDirection: "column",
  gap: 8,
  fontSize: 12,
  color: LEGEND_TEXT_STRONG,
  fontFamily: "Inter, system-ui, sans-serif",
};

const titleRow: CSSProperties = { display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" };
const swatchRow: CSSProperties = { display: "flex", alignItems: "center", gap: 6 };
const swatch: CSSProperties = { width: 12, height: 12, borderRadius: 2, flex: "none" };

export function MapLegend({ title, layer, units }: MapLegendProps) {
  const stack = useGeoMapLayers();
  const meta = useLayerMeta<LegendMeta | RasterLayerMeta>(layer);
  const onStack = stack.some((item) => item.id === layer);

  if (!onStack) {
    return (
      <div role="region" aria-label={title} style={frame}>
        No layer called &quot;{layer}&quot;.
      </div>
    );
  }
  // The layer is on the stack, but its scale has not arrived yet: draw nothing until it does.
  if (!meta) return null;

  return (
    <div role="region" aria-label={title} style={frame}>
      <div style={titleRow}>
        <span style={{ fontWeight: 600 }}>{title}</span>
        {meta.kind === "vector" && meta.projected && <ProjectedTag />}
      </div>
      {meta.kind === "raster" ? (
        <RasterRamp meta={meta} units={units} />
      ) : meta.scale.kind === "categorical" ? (
        <div style={{ display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: "6px 12px" }}>
          {meta.scale.categories.map((c, i) => (
            <span key={String(c)} style={swatchRow}>
              <span style={{ ...swatch, background: meta.scale.colors[i] }} aria-hidden="true" />
              {String(c)}
            </span>
          ))}
        </div>
      ) : (
        <Ramp scale={meta.scale} units={units} />
      )}
      {meta.kind === "vector" && meta.projected && (
        <span style={swatchRow}>
          <span
            aria-hidden="true"
            style={{ width: 22, height: 12, boxSizing: "border-box", border: `1.5px dashed ${PROJECTED_OUTLINE}`, borderRadius: 3 }}
          />
          Projected values
        </span>
      )}
      {meta.kind === "vector" && meta.hasNoData && (
        <span style={swatchRow}>
          <span aria-hidden="true" style={{ ...swatch, background: NO_DATA }} />
          No data
        </span>
      )}
    </div>
  );
}

/**
 * A raster's continuous gradient, with the range's minimum, midpoint and maximum underneath. The
 * legend's `units` overrides the layer's own; units go on the first and last label only.
 */
function RasterRamp({ meta, units }: { meta: RasterLayerMeta; units?: string }) {
  const [min, max] = meta.range;
  const unit = units ?? meta.units;
  const scale = { kind: "sequential" as const };
  const labels = [
    formatValue(min, scale, unit),
    formatValue((min + max) / 2, scale),
    formatValue(max, scale, unit),
  ];
  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
      <div
        aria-hidden="true"
        style={{ height: 12, borderRadius: 3, background: colormapGradient(meta.colormap) }}
      />
      <div style={{ display: "flex", justifyContent: "space-between", fontSize: 11, color: LEGEND_TEXT }}>
        {labels.map((l, i) => (
          <span key={i}>{l}</span>
        ))}
      </div>
    </div>
  );
}

/** The numeric ramp: one segment per class, with a label under each boundary. */
function Ramp({ scale, units }: { scale: NumericScale; units?: string }) {
  const labels = breakLabels(scale, units);
  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
      <div style={{ display: "flex", height: 12, borderRadius: 3, overflow: "hidden" }} aria-hidden="true">
        {scale.colors.map((c, i) => (
          <div key={i} style={{ flex: 1, background: c }} />
        ))}
      </div>
      <div style={{ display: "flex", justifyContent: "space-between", fontSize: 11, color: LEGEND_TEXT }}>
        {labels.map((l, i) => (
          <span key={i}>{l}</span>
        ))}
      </div>
    </div>
  );
}
