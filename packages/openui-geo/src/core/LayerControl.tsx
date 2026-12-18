// LayerControl: a panel that shows, hides, fades and reorders the layers on one GeoMap. It changes
// only the registry's user overrides, so nothing is fetched and nothing is sent to the model (rule 6).
import { useState, type CSSProperties } from "react";
import { useGeoMapContext, useGeoMapLayers } from "./layer-registry";

export interface LayerControlProps {
  /** Ids of the layers to list. Default: every layer on the map. */
  layers?: string[];
  /** Whether users can drag or move layers. Default true. */
  allowReorder?: boolean;
  /** Whether each layer has an opacity slider. Default true. */
  showOpacity?: boolean;
}

/** A row's name, from its layer id: `change_by_ward` reads "Change by ward". */
export function layerName(id: string): string {
  const words = id.replace(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The name in aria-labels: the same words with a lower-case first letter, as the mockup has them. */
function ariaName(id: string): string {
  const name = layerName(id);
  return name.charAt(0).toLowerCase() + name.slice(1);
}

const panel: CSSProperties = {
  position: "absolute",
  top: 16,
  right: 16,
  width: 212,
  zIndex: 2,
  background: "#fff",
  border: "1px solid #e5e7eb",
  borderRadius: 10,
  fontSize: 13,
  color: "#111827",
  boxSizing: "border-box",
};
const rowStyle: CSSProperties = {
  display: "flex",
  flexDirection: "column",
  gap: 6,
  padding: "8px 10px",
  borderBottom: "1px solid #eceef1",
};
const hint: CSSProperties = { padding: "6px 10px", fontSize: 11, color: "#4b5563", lineHeight: 1.4 };
const moveButton: CSSProperties = {
  width: 22,
  height: 22,
  padding: 0,
  border: "1px solid #d1d5db",
  borderRadius: 6,
  background: "#fff",
  cursor: "pointer",
  fontSize: 11,
  lineHeight: 1,
};

/**
 * Lists the layers top first, the reverse of the stack, with a checkbox, a percent label and an
 * opacity slider per layer. The move buttons and drag handles are disabled where a move would not
 * change anything: at the ends of the list and at the boundary between the two bands.
 */
export function LayerControl({ layers, allowReorder = true, showOpacity = true }: LayerControlProps) {
  const { registry } = useGeoMapContext();
  const stack = useGeoMapLayers();
  const [dragging, setDragging] = useState<string | null>(null);
  const wanted = layers ? new Set(layers) : undefined;
  const rows = stack.map((s, index) => ({ ...s, index })).reverse().filter((r) => !wanted || wanted.has(r.id));

  return (
    <div role="group" aria-label="Layers" style={panel}>
      <ul style={{ listStyle: "none", margin: 0, padding: 0 }}>
        {rows.map((row) => {
          const state = registry.effective(row.id);
          if (!state) return null;
          const name = layerName(row.id);
          const aria = ariaName(row.id);
          const percent = Math.round(state.opacity * 100);
          const canUp = registry.clampMove(row.id, row.index + 1) !== row.index;
          const canDown = registry.clampMove(row.id, row.index - 1) !== row.index;
          return (
            <li
              key={row.id}
              draggable={allowReorder}
              onDragStart={(e) => {
                setDragging(row.id);
                e.dataTransfer?.setData("text/plain", row.id);
              }}
              onDragOver={(e) => {
                if (allowReorder && dragging) e.preventDefault();
              }}
              onDrop={(e) => {
                e.preventDefault();
                if (dragging) registry.moveTo(dragging, row.index);
                setDragging(null);
              }}
              onDragEnd={() => setDragging(null)}
              style={{ ...rowStyle, background: dragging === row.id ? "#f8f9ff" : undefined }}
            >
              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                {allowReorder && (
                  <span aria-hidden="true" style={{ color: "#9ca3af", cursor: "grab", userSelect: "none" }}>
                    ⋮⋮
                  </span>
                )}
                <input
                  type="checkbox"
                  aria-label={`Show ${aria}`}
                  checked={state.visible}
                  onChange={(e) => registry.setOverride(row.id, { visible: e.target.checked })}
                  style={{ margin: 0, accentColor: "#3b4fd8" }}
                />
                <span style={{ flex: 1, fontWeight: 600 }}>{name}</span>
                <span style={{ fontSize: 11, color: "#4b5563" }}>{percent}%</span>
                {allowReorder && (
                  <>
                    <button
                      type="button"
                      aria-label={`Move ${aria} up`}
                      disabled={!canUp}
                      onClick={() => registry.moveTo(row.id, row.index + 1)}
                      style={moveButton}
                    >
                      ↑
                    </button>
                    <button
                      type="button"
                      aria-label={`Move ${aria} down`}
                      disabled={!canDown}
                      onClick={() => registry.moveTo(row.id, row.index - 1)}
                      style={moveButton}
                    >
                      ↓
                    </button>
                  </>
                )}
              </div>
              {showOpacity && (
                <input
                  type="range"
                  min={0}
                  max={100}
                  step={1}
                  value={percent}
                  aria-label={`Opacity of ${aria}`}
                  onChange={(e) => registry.setOverride(row.id, { opacity: Number(e.target.value) / 100 })}
                  style={{ margin: "0 0 0 18px", accentColor: "#3b4fd8" }}
                />
              )}
            </li>
          );
        })}
      </ul>
      <div style={hint}>
        {allowReorder ? "Top of the list draws on top. Drag the handle to reorder." : "Top of the list draws on top."}
      </div>
    </div>
  );
}
