// OpenUI registration for TimeSlider. A control, not a layer: it sets the period on the layers
// bound to its dataset, and never calls the model (rule 6). Public contract (rule 5): `dataset` is
// the only required prop, and every other prop is optional, so the change is additive (minor).
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { TimeSlider as CoreTimeSlider } from "../core/TimeSlider";
import { registerGeoChild } from "./children";
import { DATASET_ID } from "./ids";
import { COLUMN } from "./VectorLayer.schema";

/** A period as a year ("2024") or an ISO date ("2024-03-01"). */
const PERIOD = /^(\d{4}|\d{4}-\d{2}-\d{2})$/;

export const timeSliderProps = z
  .object({
    dataset: z
      .string()
      .regex(DATASET_ID, "Use a dataset ID such as proj_wards (never coordinates or GeoJSON)")
      .describe(
        "The dataset ID to step through: a projection (proj_) or any dataset with a period column. Never coordinates.",
      ),
    periodField: z
      .string()
      .regex(COLUMN, "Use a lower-case column name")
      .nullish()
      .describe("The column the layers' tiles carry the period in. Default period."),
    autoplay: z
      .boolean()
      .nullish()
      .describe("Start playing on load, stepping to the last period. Default false. Autoplay is off when reduced motion is requested."),
    step: z
      .enum(["year", "month"])
      .nullish()
      .describe(
        "How far one step goes: year or month. For periods that are years, each step is one period, so month means the same as year. Default year.",
      ),
    initial: z
      .union([
        z.string().regex(PERIOD, "Use a year such as 2024, or an ISO date such as 2024-03-01"),
        z.number().int().min(1000).max(9999),
      ])
      .nullish()
      .describe("The period to start on, as a year (2024) or an ISO date. Default: the last period."),
  })
  .strict();

export const TimeSlider = defineComponent({
  name: "TimeSlider",
  props: timeSliderProps,
  description:
    "A slider on the map that steps through a dataset's periods (years, or ISO dates) and sets the period on every layer bound to that dataset. Observed periods are solid and projected ones dashed. Works locally in the browser and never calls the model. Place it inside a GeoMap.",
  component: ({ props }) =>
    createElement(CoreTimeSlider, {
      dataset: props.dataset,
      periodField: props.periodField ?? undefined,
      autoplay: props.autoplay ?? undefined,
      step: props.step ?? undefined,
      initial: props.initial ?? undefined,
    }),
});

registerGeoChild(TimeSlider, "control");
