// MapLegend: a 212px card at the bottom-right of GeoMap that explains one VectorLayer's colours.
// It reads the layer's scale from the layer registry (`meta`), so it never calls the model or
// the server, and it draws from the same palette as the map fill.
import { useSyncExternalStore, type CSSProperties } from "react";
import { useGeoMapContext, useGeoMapLayers, useLayerMeta } from "./layer-registry";
import { ProjectedTag } from "./ProjectedTag";
import { LEGEND_TEXT, LEGEND_TEXT_STRONG, NO_DATA, PROJECTED_OUTLINE } from "./palette";
import type { LayerProjectedMeta } from "./projected";
import { colormapGradient } from "./raster-colormaps";
import type { RasterLayerMeta } from "./RasterLayer";
import { breakLabels, formatValue, type NumericScale, type Scale } from "./scale";
import { hexToRgb } from "./contrast";
import { HATCH_ALPHA, HATCH_COLOR, isUncertaintyMeta, type UncertaintyMeta, type UncertaintyStyle } from "./uncertainty";

/**
 * What the legend reads from a class-coloured layer's meta (VectorLayer, ChangeLayer): its scale,
 * and whether the values shown are projected. `kind` tells it apart from a RasterLayer's meta.
 */
export interface LegendMeta extends LayerProjectedMeta {
  kind: "vector";
  scale: Scale;
  /** Reserved for the "No data" row; a layer sets it only when it has areas without a value. */
  hasNoData?: boolean;
  /** A levels layer: the title of the level on show ("Wards", "Counties"), in place of `title`. */
  levelTitle?: string;
  /** A levels layer: true when the level on show is a roll-up of the finest dataset. */
  rolledUp?: boolean;
}

/** The card width in pixels. */
export const LEGEND_WIDTH = 212;
/** Distance from the bottom edge. MapLibre's compact attribution button sits in the same corner (about 24px tall), so the legend clears it. */
export const LEGEND_BOTTOM = 40;
/** The attribution button's height that the legend clears. */
export const ATTRIBUTION_HEIGHT = 24;

/** What a MapLegend can read from a layer: a class or ramp scale, a raster range, or (for the key) an uncertainty layer. */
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
  // At least LEGEND_WIDTH, and as wide as its labels need: a long last label with units
  // ("6,000/km²") must not run out of the card.
  minWidth: LEGEND_WIDTH,
  width: "max-content",
  maxWidth: "calc(100% - 32px)",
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

/** The wide-range key's swatch: the hatch at the map's strength, or a grey that fades to white. */
const HATCH_RGB = hexToRgb(HATCH_COLOR).join(", ");
const WIDE_RANGE_SWATCH: Record<UncertaintyStyle, CSSProperties> = {
  hatch: {
    backgroundImage: `repeating-linear-gradient(-45deg, rgba(${HATCH_RGB}, ${HATCH_ALPHA}) 0 2px, transparent 2px 4px)`,
    backgroundColor: "#ffffff",
    border: `1px solid ${NO_DATA}`,
  },
  fade: { backgroundImage: "linear-gradient(to right, #6b7280, #f3f4f6)" },
};

/**
 * The uncertainty meta of a visible layer on the map that has ranges to draw, or undefined. A hidden
 * layer (LayerControl), one in error and an empty layer (no meta) give none. The legend re-renders on
 * every registry change, so the key follows a hide or a period change.
 */
export function useWideRangeKey(): UncertaintyMeta | undefined {
  const { registry } = useGeoMapContext();
  useSyncExternalStore(registry.subscribe, registry.getSnapshot);
  useSyncExternalStore(registry.subscribe, registry.statuses);
  for (const [id, meta] of registry.metas()) {
    if (!isUncertaintyMeta(meta)) continue;
    if (!registry.effective(id)?.visible) continue;
    if (registry.statuses().get(id)?.status === "error") continue;
    return meta;
  }
  return undefined;
}

const titleRow: CSSProperties = { display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" };
const swatchRow: CSSProperties = { display: "flex", alignItems: "center", gap: 6 };
const swatch: CSSProperties = { width: 12, height: 12, borderRadius: 2, flex: "none" };
const rolledUpTag: CSSProperties = { fontSize: 11, color: "#374151", border: "1px solid #d1d5db", borderRadius: 4, padding: "1px 6px" };

export function MapLegend({ title, layer, units }: MapLegendProps) {
  const stack = useGeoMapLayers();
  const meta = useLayerMeta<LegendMeta | RasterLayerMeta | UncertaintyMeta>(layer);
  const wide = useWideRangeKey();
  const onStack = stack.some((item) => item.id === layer);

  if (!onStack) {
    return (
      <div role="region" aria-label={title} style={frame}>
        No layer called &quot;{layer}&quot;.
      </div>
    );
  }
  // The layer is on the stack, but its scale has not arrived yet: draw nothing until it does. An
  // UncertaintyLayer has no scale to explain, so the card has nothing to draw for it.
  if (!meta || isUncertaintyMeta(meta)) return null;

  return (
    <div role="region" aria-label={title} style={frame}>
      <div style={titleRow}>
        <span style={{ fontWeight: 600 }}>{meta.kind === "vector" && meta.levelTitle ? meta.levelTitle : title}</span>
        {meta.kind === "vector" && meta.rolledUp && <span style={rolledUpTag}>Rolled up</span>}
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
      {wide && (
        <span style={swatchRow}>
          <span aria-hidden="true" style={{ ...WIDE_RANGE_SWATCH[wide.style], width: 22, height: 12, boxSizing: "border-box", borderRadius: 3 }} />
          Wide scenario range
        </span>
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
      <div style={{ display: "flex", justifyContent: "space-between", gap: 12, fontSize: 11, color: LEGEND_TEXT }}>
        {labels.map((l, i) => (
          <span key={i}>{l}</span>
        ))}
      </div>
    </div>
  );
}
