// ScenarioControl: a Low / Baseline / High switch for one GeoMap. It only sets the map's scenario in
// the registry; projection layers on the map redraw for it. It is a control: no LLM call, no fetch,
// no dataset registration (rule 6).
import { useEffect, type CSSProperties } from "react";
import { layerName } from "./LayerControl";
import { useGeoMapContext, useScenario } from "./layer-registry";

export const DEFAULT_SCENARIO = "baseline";
const STANDARD = ["low", "baseline", "high"];

export interface ScenarioControlProps {
  /** The scenario the map starts on. Default `baseline`. */
  defaultValue?: string;
}

const group: CSSProperties = {
  position: "absolute",
  top: 16,
  left: "50%",
  transform: "translateX(-50%)",
  zIndex: 2,
  display: "inline-flex",
  background: "#fff",
  border: "1px solid #d1d5db",
  borderRadius: 999,
  padding: 2,
  fontSize: 12,
  color: "#111827",
  boxSizing: "border-box",
};
const option: CSSProperties = {
  border: 0,
  borderRadius: 999,
  padding: "4px 12px",
  background: "transparent",
  color: "inherit",
  cursor: "pointer",
  font: "inherit",
};

/** The segmented control. Low, Baseline and High, plus the default when it is another named scenario. */
export function ScenarioControl({ defaultValue = DEFAULT_SCENARIO }: ScenarioControlProps) {
  const { registry } = useGeoMapContext();
  const value = useScenario();

  // The map starts on the default scenario. Until this runs, projection layers draw every scenario.
  useEffect(() => {
    registry.setScenario(defaultValue);
  }, [registry, defaultValue]);

  const names = STANDARD.includes(defaultValue) ? STANDARD : [...STANDARD, defaultValue];
  return (
    <div role="group" aria-label="Scenario" style={group}>
      {names.map((name) => {
        const pressed = value === name;
        return (
          <button
            key={name}
            type="button"
            aria-pressed={pressed}
            onClick={() => registry.setScenario(name)}
            style={{ ...option, background: pressed ? "#3b4fd8" : "transparent", color: pressed ? "#fff" : "#111827", fontWeight: pressed ? 600 : 400 }}
          >
            {layerName(name)}
          </button>
        );
      })}
    </div>
  );
}
