// The "Projected" pill: a dashed outline, sentence case. Shown on the map and in the legend only
// when the values shown are projected. Observed values never get it.
import type { CSSProperties } from "react";
import { PROJECTED_OUTLINE, TEXT_DARK } from "./palette";
import { PROJECTED_TAG_TEXT } from "./projected";

const tag: CSSProperties = {
  display: "inline-block",
  boxSizing: "border-box",
  fontSize: 12,
  fontWeight: 600,
  lineHeight: 1.4,
  color: TEXT_DARK,
  background: "#ffffff",
  border: `1.5px dashed ${PROJECTED_OUTLINE}`,
  borderRadius: 999,
  padding: "2px 10px",
  whiteSpace: "nowrap",
  fontFamily: "Inter, system-ui, sans-serif",
};

export function ProjectedTag() {
  return (
    <span role="note" aria-label="Projected values" style={tag}>
      {PROJECTED_TAG_TEXT}
    </span>
  );
}
