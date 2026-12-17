import type { CSSProperties } from "react";

const fill: CSSProperties = { position: "absolute", inset: 0, background: "#eceef1", zIndex: 2 };

/** Skeleton and progress card shown until the first data or tile event. */
export function MapLoading() {
  return (
    <div style={fill} data-testid="map-loading">
      <div style={{ position: "absolute", left: 72, top: 20, width: "30%", height: 36, borderRadius: 8, background: "#e2e5e9" }} />
      <div style={{ position: "absolute", right: 20, top: 20, width: 120, height: 90, borderRadius: 8, background: "#e2e5e9" }} />
      <div
        style={{
          position: "absolute",
          left: "50%",
          top: "50%",
          transform: "translate(-50%, -50%)",
          background: "#fff",
          border: "1px solid #e5e7eb",
          borderRadius: 10,
          padding: 16,
          width: 240,
          display: "flex",
          flexDirection: "column",
          gap: 10,
          fontFamily: "Inter, system-ui, sans-serif",
        }}
      >
        <span style={{ fontSize: 13, fontWeight: 600, color: "#111827" }}>Loading tiles from geo-server</span>
        <div
          role="progressbar"
          aria-label="Loading tiles from geo-server"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={60}
          style={{ height: 4, borderRadius: 2, background: "#e5e7eb" }}
        >
          <div style={{ width: "60%", height: 4, borderRadius: 2, background: "#3b4fd8" }} />
        </div>
      </div>
    </div>
  );
}
