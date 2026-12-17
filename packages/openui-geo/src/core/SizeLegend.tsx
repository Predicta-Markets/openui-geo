import { radiusScale } from "./point-data";

export interface SizeLegendProps {
  title: string;
  /** Smallest and largest value of the sized column. */
  domain: [number, number];
  /** Radius range in pixels, as used for the points. */
  range: readonly [number, number];
}

/**
 * Three reference circles on the same scale as the points. A small stand-in for `MapLegend`
 * (OUG-12) that OUG-12 can replace; it draws nothing unless the domain is a real range.
 */
export function SizeLegend({ title, domain, range }: SizeLegendProps) {
  const [lo, hi] = domain;
  const scale = radiusScale(domain, range);
  const values = hi > lo ? [lo, (lo + hi) / 2, hi] : [lo];
  const biggest = Math.ceil(scale(hi) * 2) + 2;
  return (
    <div
      aria-label={`Size key: ${title}`}
      style={{
        position: "absolute",
        right: 16,
        bottom: 16,
        zIndex: 2,
        background: "#fff",
        border: "1px solid #e5e7eb",
        borderRadius: 8,
        padding: "8px 12px",
        display: "flex",
        alignItems: "center",
        gap: 14,
        fontSize: 12,
        color: "#374151",
      }}
    >
      <span style={{ fontWeight: 600, color: "#111827" }}>{title}</span>
      {values.map((v) => {
        const d = Math.ceil(scale(v) * 2);
        return (
          <span key={v} style={{ display: "flex", alignItems: "center", gap: 6 }}>
            <svg width={biggest} height={biggest} aria-hidden="true">
              <circle
                cx={biggest / 2}
                cy={biggest / 2}
                r={d / 2}
                fill="#3b4fd8"
                fillOpacity={0.55}
              />
            </svg>
            {Math.round(v).toLocaleString("en-GB")}
          </span>
        );
      })}
    </div>
  );
}
