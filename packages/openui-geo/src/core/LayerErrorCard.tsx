import { useState, type CSSProperties } from "react";
import type { LayerStatus } from "./layer-registry";

export interface RetryInfo {
  component: string;
  dataset?: string;
}

const card: CSSProperties = {
  background: "#fef2f2",
  border: "1px solid #fecaca",
  borderRadius: 10,
  padding: 12,
  display: "flex",
  flexDirection: "column",
  gap: 8,
  fontFamily: "Inter, system-ui, sans-serif",
  color: "#7f1d1d",
  maxWidth: 360,
};
const mono: CSSProperties = {
  fontFamily: "'JetBrains Mono', ui-monospace, monospace",
  fontSize: 12,
  color: "#7f1d1d",
  margin: 0,
  wordBreak: "break-word",
};
const primary: CSSProperties = {
  background: "#111827",
  color: "#fff",
  border: "1px solid #111827",
  borderRadius: 8,
  padding: "6px 12px",
  fontSize: 12,
  cursor: "pointer",
};
const secondary: CSSProperties = {
  background: "#fff",
  color: "#111827",
  border: "1px solid #d1d5db",
  borderRadius: 8,
  padding: "6px 12px",
  fontSize: 12,
  cursor: "pointer",
};

/** Inline error for one layer. Shows only ids, codes and messages, never rows or geometry. */
export function LayerErrorCard({
  layer,
  onRetry,
}: {
  layer: LayerStatus;
  onRetry?: (info: RetryInfo) => void;
}) {
  const [open, setOpen] = useState(false);
  const component = layer.component ?? "Layer";
  const err = layer.error ?? { code: "error", message: "Unknown error" };
  return (
    <div role="alert" style={card}>
      <strong style={{ fontSize: 14, fontWeight: 600 }}>One layer couldn&apos;t be drawn</strong>
      <p style={mono}>
        {component}: {err.message}
      </p>
      <span style={{ fontSize: 12, color: "#4b5563" }}>The other layers on this map still render.</span>
      <div style={{ display: "flex", gap: 8 }}>
        {onRetry && (
          <button
            type="button"
            style={primary}
            onClick={() => onRetry({ component, dataset: layer.dataset })}
          >
            Ask again
          </button>
        )}
        <button type="button" style={secondary} aria-expanded={open} onClick={() => setOpen(!open)}>
          Show details
        </button>
      </div>
      {open && (
        <dl style={{ ...mono, color: "#4b5563", margin: 0 }}>
          <div>Code: {err.code}</div>
          {err.httpStatus !== undefined && <div>HTTP status: {err.httpStatus}</div>}
          {layer.dataset && <div>Dataset: {layer.dataset}</div>}
        </dl>
      )}
    </div>
  );
}
