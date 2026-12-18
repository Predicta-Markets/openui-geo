// OpenUI registration for GeographyMatchReview. Public contract (rule 5): the one prop is the join's
// dataset ID. Rows and coordinates never come from the model: the component reads the join from geo-server.
// Each decision fires `geo.match.resolved`, so the host's agent can continue with the join.
import { defineComponent, useTriggerAction } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { GeographyMatchReview as CoreGeographyMatchReview, type MatchResolution } from "../core/GeographyMatchReview";

/** A join ID: `ds_` and lower-case letters, digits or underscores. Arrays and coordinates do not match. */
export const JOIN_ID = /^ds_[a-z0-9_]+$/;

export const geographyMatchProps = z
  .object({
    join: z
      .string()
      .regex(JOIN_ID, "Use the join's dataset ID, for example ds_3f2a9c")
      .describe("Dataset ID of a geography join, as returned by match_geography"),
  })
  .strict();

/** Wires each decision to an OpenUI action the host can send to its agent. */
function GeographyMatchWithActions({ joinId }: { joinId: string }) {
  const triggerAction = useTriggerAction();
  const onResolved = (r: MatchResolution) => {
    void triggerAction(`Match updated: ${r.accepted.length} rows in the join`, undefined, {
      type: "geo.match.resolved",
      params: { join: r.join, accepted: r.accepted, left_out: r.left_out, unmatched_rows: r.unmatched_rows },
    });
  };
  return createElement(CoreGeographyMatchReview, { joinId, onResolved });
}

export const GeographyMatchReview = defineComponent({
  name: "GeographyMatchReview",
  props: geographyMatchProps,
  description:
    "Rows of a column that did not match a code of the geography (for example ward names), with a suggestion and a confidence. The user accepts, picks a code, or leaves a row out; the source data is not changed. Takes a join ID from match_geography only.",
  component: ({ props }) => createElement(GeographyMatchWithActions, { joinId: props.join }),
});
