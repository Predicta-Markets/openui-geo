import { defineComponent, useTriggerAction } from "@openuidev/react-lang";
import { createElement, Fragment, type ReactNode } from "react";
import { z } from "zod";
import { BASEMAP_NAMES, GeoMap, type GeoMapProps, type RetryInfo } from "../core";
import { checkChildren, GeoChildPlaceholder, geoChildren, MAX_LAYERS } from "./children";

function childUnion(): z.ZodType {
  const refs = geoChildren().map((c) => c.component.ref);
  if (refs.length === 0) return GeoChildPlaceholder.ref as unknown as z.ZodType;
  if (refs.length === 1) return refs[0] as unknown as z.ZodType;
  return z.union(refs as unknown as [z.ZodType, z.ZodType, ...z.ZodType[]]);
}

const view = z.object({
  center: z
    .tuple([z.number().min(-180).max(180), z.number().min(-90).max(90)])
    .optional()
    .describe("View centre as [longitude, latitude]"),
  zoom: z.number().min(0).max(22).optional().describe("Initial zoom, 0 to 22"),
  basemap: z.enum(BASEMAP_NAMES).default("light").describe("Named basemap style"),
});

/** Readable problems with the view props. OpenUI's runtime check does not enforce ranges. */
function viewProblems(props: Record<string, unknown>): string[] {
  const parsed = view.safeParse({
    center: props.center ?? undefined,
    zoom: props.zoom ?? undefined,
    basemap: props.basemap ?? undefined,
  });
  return parsed.success
    ? []
    : parsed.error.issues.map((i) => `${i.path.join(".") || "map"}: ${i.message}`);
}

/** Wires "Ask again" to an OpenUI action the host can send to its agent. */
function GeoMapWithActions(props: GeoMapProps & { children?: ReactNode }) {
  const triggerAction = useTriggerAction();
  const onRetry = (info: RetryInfo) => {
    void triggerAction(`Ask again: ${info.component}`, undefined, {
      type: "geo.retry",
      params: { component: info.component, dataset: info.dataset },
    });
  };
  return createElement(GeoMap, { ...props, onRetry });
}

/**
 * Build the GeoMap definition from the children registered so far. Call it after every layer
 * and control module has registered (see `src/openui/index.ts`).
 */
export function defineGeoMap() {
  return defineComponent({
    name: "GeoMap",
    description:
      "A map card that holds layers and controls (never tables or charts). Takes at most 8 layers; controls are not counted.",
    props: view.extend({
      children: z
        .array(childUnion())
        .refine((items) => checkChildren(items).length === 0, {
          message: `A map holds only layers and controls, at most ${MAX_LAYERS} layers`,
        })
        .optional()
        .describe("Layers and controls only"),
    }),
    component: ({ props, renderNode }) => {
      const problems = [...viewProblems(props), ...checkChildren(props.children)];
      if (problems.length > 0) {
        return createElement(
          "div",
          {
            role: "alert",
            style: {
              border: "1px solid #e5e7eb",
              borderRadius: 12,
              padding: 16,
              color: "#991b1b",
              background: "#fff",
            },
          },
          createElement("strong", null, "This map cannot be shown"),
          createElement(
            "ul",
            null,
            problems.map((p) => createElement("li", { key: p }, p)),
          ),
        );
      }
      return createElement(
        GeoMapWithActions,
        { center: props.center, zoom: props.zoom, basemap: props.basemap },
        props.children?.map((child, i) => createElement(Fragment, { key: i }, renderNode(child))),
      );
    },
  });
}
