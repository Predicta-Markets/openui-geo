// ScenarioCompare: two layer configs on one view, swiped or side by side. Each side is a dataset with
// an optional scenario and period; the two sides may share a dataset or use two. Switching is a
// client-side filter (no LLM call, no registration). The camera is shared between the maps through
// GeoMap's `view` and `onMove`, so both maps follow whichever one the user moves.
import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { DEFAULT_CENTER, DEFAULT_ZOOM, GeoMap, type MapView } from "./GeoMap";
import { layerName } from "./LayerControl";
import { useDataset } from "./hooks";
import { scenarioFilter } from "./scenario-source";
import type { ClassesSpec, CategoryValue, ScaleKind } from "./scale";
import { VectorLayer } from "./VectorLayer";

export type CompareMode = "swipe" | "split";

/** One side of the comparison: a dataset, and the scenario or period it shows. */
export interface CompareSide {
  dataset: string;
  scenario?: string;
  period?: string;
}

export interface ScenarioCompareProps {
  left: CompareSide;
  right: CompareSide;
  colorBy: string;
  scale: ScaleKind;
  breaks?: number[];
  classes?: ClassesSpec;
  categories?: CategoryValue[];
  /** Column shown on each area in the tooltip. */
  label?: string;
  /** Captions for the two sides. Default: the scenario name, else the period, else the dataset name. */
  labels?: { left?: string; right?: string };
  /** Starting mode. The user can switch between the two. Default `swipe`. */
  mode?: CompareMode;
  center?: [number, number];
  zoom?: number;
  basemap?: string;
  height?: number;
}

const headerRow: CSSProperties = {
  display: "flex",
  alignItems: "center",
  justifyContent: "space-between",
  gap: 12,
  flexWrap: "wrap",
  marginBottom: 8,
  fontSize: 12,
  color: "#111827",
};
const chip: CSSProperties = {
  display: "inline-block",
  border: "1px solid #d1d5db",
  borderRadius: 999,
  padding: "2px 10px",
  marginRight: 6,
  background: "#fff",
  fontWeight: 600,
};
const projectedTag: CSSProperties = {
  border: "1.5px dashed #374151",
  borderRadius: 999,
  padding: "1px 8px",
  fontSize: 11,
  fontWeight: 600,
};
const toggleGroup: CSSProperties = {
  display: "inline-flex",
  border: "1px solid #d1d5db",
  borderRadius: 999,
  padding: 2,
  background: "#fff",
};
const toggleButton: CSSProperties = { border: 0, borderRadius: 999, padding: "4px 10px", background: "transparent", cursor: "pointer", font: "inherit" };
const KEY_STEP = 2;

/** The caption of one side when the hosts gave none. */
function defaultCaption(side: CompareSide, datasetName: string | undefined): string {
  if (side.scenario) return layerName(side.scenario);
  if (side.period) return side.period;
  return datasetName ?? side.dataset;
}

export function ScenarioCompare({
  left,
  right,
  colorBy,
  scale,
  breaks,
  classes,
  categories,
  label,
  labels,
  mode: startMode = "swipe",
  center = DEFAULT_CENTER,
  zoom = DEFAULT_ZOOM,
  basemap,
  height = 420,
}: ScenarioCompareProps) {
  const [mode, setMode] = useState<CompareMode>(startMode);
  const [divider, setDivider] = useState(50);
  const [view, setView] = useState<MapView>({ center, zoom });
  const frame = useRef<HTMLDivElement>(null);
  const dragging = useRef(false);
  // Shown as a ring on the handle, since the divider itself has no outline.
  const [dividerFocused, setDividerFocused] = useState(false);

  // A new starting view from the host moves the shared camera; user moves do not change these props.
  const [centerX, centerY] = center;
  useEffect(() => setView({ center: [centerX, centerY], zoom }), [centerX, centerY, zoom]);
  useEffect(() => setMode(startMode), [startMode]);

  const leftData = useDataset(left.dataset);
  const rightData = useDataset(right.dataset);
  const projected = leftData.data?.kind === "projection" || rightData.data?.kind === "projection";
  const captions = {
    left: labels?.left ?? defaultCaption(left, leftData.data?.name),
    right: labels?.right ?? defaultCaption(right, rightData.data?.name),
  };

  /** One side's map: its own GeoMap, the shared camera, and one VectorLayer with the side's filter. */
  const sideMap = (key: "left" | "right", side: CompareSide) => (
    <GeoMap view={view} onMove={setView} basemap={basemap} height={height}>
      <VectorLayer
        id={`compare-${key}`}
        dataset={side.dataset}
        colorBy={colorBy}
        scale={scale}
        breaks={breaks}
        classes={classes}
        categories={categories}
        label={label}
        extraFilter={scenarioFilter(side)}
      />
    </GeoMap>
  );

  const setFromPointer = (clientX: number) => {
    const box = frame.current?.getBoundingClientRect();
    if (!box || box.width <= 0) return;
    setDivider(clamp(((clientX - box.left) / box.width) * 100));
  };

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const next: Record<string, number> = {
      ArrowLeft: divider - KEY_STEP,
      ArrowRight: divider + KEY_STEP,
      ArrowDown: divider - KEY_STEP,
      ArrowUp: divider + KEY_STEP,
      Home: 0,
      End: 100,
    };
    const value = next[e.key];
    if (value === undefined) return;
    e.preventDefault();
    setDivider(clamp(value));
  };

  return (
    <div>
      <div style={headerRow}>
        <div>
          <span style={chip}>{captions.left}</span>
          <span style={chip}>{captions.right}</span>
          {projected && <span style={projectedTag}>Projected</span>}
        </div>
        <div role="group" aria-label="Compare mode" style={toggleGroup}>
          <button type="button" aria-pressed={mode === "swipe"} onClick={() => setMode("swipe")} style={{ ...toggleButton, background: mode === "swipe" ? "#3b4fd8" : "transparent", color: mode === "swipe" ? "#fff" : "#111827" }}>
            Swipe
          </button>
          <button type="button" aria-pressed={mode === "split"} onClick={() => setMode("split")} style={{ ...toggleButton, background: mode === "split" ? "#3b4fd8" : "transparent", color: mode === "split" ? "#fff" : "#111827" }}>
            Side by side
          </button>
        </div>
      </div>

      {mode === "swipe" ? (
        <div ref={frame} style={{ position: "relative", height, borderRadius: 12, overflow: "hidden" }}>
          <div style={{ position: "absolute", inset: 0 }}>{sideMap("left", left)}</div>
          {/* The right map shows only to the right of the divider; clip-path also clips its pointer events. */}
          <div style={{ position: "absolute", inset: 0, clipPath: `inset(0 0 0 ${divider}%)` }}>{sideMap("right", right)}</div>
          <div
            role="slider"
            tabIndex={0}
            aria-label="Comparison divider"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(divider)}
            aria-valuetext={`${captions.left} on the left, ${captions.right} on the right`}
            onKeyDown={onKey}
            onFocus={() => setDividerFocused(true)}
            onBlur={() => setDividerFocused(false)}
            onPointerDown={(e: PointerEvent<HTMLDivElement>) => {
              dragging.current = true;
              e.currentTarget.setPointerCapture?.(e.pointerId);
              setFromPointer(e.clientX);
            }}
            onPointerMove={(e: PointerEvent<HTMLDivElement>) => {
              if (dragging.current) setFromPointer(e.clientX);
            }}
            onPointerUp={() => {
              dragging.current = false;
            }}
            onPointerCancel={() => {
              dragging.current = false;
            }}
            style={{
              position: "absolute",
              top: 0,
              bottom: 0,
              left: `${divider}%`,
              width: 28,
              marginLeft: -14,
              cursor: "ew-resize",
              touchAction: "none",
              zIndex: 4,
              outline: "none",
              display: "flex",
              justifyContent: "center",
            }}
          >
            <span style={{ width: 2, background: "#fff", boxShadow: "0 0 0 1px rgba(17,24,39,0.25)" }} />
            <span
              aria-hidden="true"
              style={{
                position: "absolute",
                top: "50%",
                transform: "translateY(-50%)",
                width: 28,
                height: 28,
                borderRadius: 999,
                background: "#fff",
                boxShadow: dividerFocused ? "0 0 0 3px #3b4fd8, 0 1px 3px rgba(17,24,39,0.3)" : "0 1px 3px rgba(17,24,39,0.3)",
                display: "flex",
                alignItems: "center",
                justifyContent: "center",
                fontSize: 12,
                color: "#111827",
              }}
            >
              ‹ ›
            </span>
          </div>
        </div>
      ) : (
        <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
          <div role="region" aria-label={captions.left}>
            {sideMap("left", left)}
          </div>
          <div role="region" aria-label={captions.right}>
            {sideMap("right", right)}
          </div>
        </div>
      )}
    </div>
  );
}

function clamp(value: number): number {
  return Math.min(100, Math.max(0, value));
}
