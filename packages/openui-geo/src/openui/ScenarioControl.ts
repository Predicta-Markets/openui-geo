// OpenUI registration for ScenarioControl: a Low / Baseline / High switch inside a GeoMap. A control,
// not a layer, so it is not counted in the 8 layers. It only sets the map's scenario (rule 6).
// Public contract (rule 5): every prop is optional, so the change is additive (minor).
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { ScenarioControl as CoreScenarioControl } from "../core/ScenarioControl";
import { registerGeoChild } from "./children";
import { SCENARIO_NAME } from "./scenario";

export const scenarioControlProps = z
  .object({
    defaultValue: SCENARIO_NAME.nullish().describe(
      "The scenario the map starts on: low, baseline, high or a named scenario. Default baseline.",
    ),
  })
  .strict();

export const ScenarioControl = defineComponent({
  name: "ScenarioControl",
  props: scenarioControlProps,
  description:
    "A Low / Baseline / High switch placed inside a GeoMap. Projection layers on the map redraw for the scenario the user picks. Works locally in the browser and never calls the model. Place it inside a GeoMap, not on its own.",
  component: ({ props }) => createElement(CoreScenarioControl, { defaultValue: props.defaultValue ?? undefined }),
});

registerGeoChild(ScenarioControl, "control");
