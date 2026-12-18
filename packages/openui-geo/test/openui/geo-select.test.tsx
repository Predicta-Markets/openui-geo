// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { createLibrary, defineComponent, Renderer } from "@openuidev/react-lang";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { z } from "zod";

vi.mock("maplibre-gl", () => ({
  Map: class {
    zoomIn = vi.fn();
    zoomOut = vi.fn();
    addControl = vi.fn();
    remove = vi.fn();
    getLayer = vi.fn();
    on = vi.fn();
    off = vi.fn();
    getZoom = vi.fn(() => 2);
    getStyle = vi.fn(() => ({ layers: [] }));
    once = vi.fn();
  },
}));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoAnswer, GeoProvider, useFeatureInteraction } from "../../src/core";
import { registerGeoChild } from "../../src/openui/children";
import { useGeoSelectAction } from "../../src/openui/actions";
import { defineGeoMap } from "../../src/openui/GeoMap";
import { defineFeatureTable } from "../../src/openui/FeatureTable";

/** A stand-in layer: one feature button. It is a real OpenUI component, placed in a GeoMap. */
const FeatureLayer = defineComponent({
  name: "FakeFeatureLayer",
  props: z.object({
    dataset: z.string(),
    feature: z.string(),
    period: z.string().optional(),
    scenario: z.string().optional(),
  }),
  description: "layer",
  component: ({ props }) => {
    const onSelect = useGeoSelectAction();
    const { select } = useFeatureInteraction(props.dataset, onSelect);
    const extra = { period: props.period, scenario: props.scenario };
    return createElement("button", {
      type: "button",
      "data-testid": "feature",
      onClick: () => select(props.feature, extra),
    }, props.feature);
  },
});
registerGeoChild(FeatureLayer, "layer");
// Build GeoMap after the layer registers, so its child union includes it.
const library = createLibrary({ components: [defineGeoMap(), FeatureLayer, defineFeatureTable()], root: "GeoMap" });

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

async function clickFeature(response: string) {
  const onAction = vi.fn();
  const host = document.createElement("div");
  document.body.append(host);
  await act(async () => {
    createRoot(host).render(
      createElement(
        GeoProvider,
        { endpoint: "http://geo.test", fetch: (async () => new Response("{}")) as typeof fetch },
        createElement(GeoAnswer, null, createElement(Renderer, { response, library, onAction })),
      ),
    );
  });
  const button = host.querySelector<HTMLButtonElement>('[data-testid="feature"]')!;
  expect(button).not.toBeNull();
  await act(async () => button.click());
  expect(onAction).toHaveBeenCalledTimes(1);
  return onAction.mock.calls[0]![0] as {
    type: string;
    params: unknown;
    humanFriendlyMessage?: string;
  };
}

describe("geo.select action", () => {
  it("sends type geo.select with dataset and feature_id under params, without period or scenario", async () => {
    const event = await clickFeature(
      `l = FakeFeatureLayer("ds_wards", "ward-makadara")\nroot = GeoMap([0, 20], 3, "light", [l])`,
    );
    expect(event.type).toBe("geo.select");
    expect(event.params).toStrictEqual({ dataset: "ds_wards", feature_id: "ward-makadara" });
    expect(event.humanFriendlyMessage).toBe("Selected ward-makadara");
  });

  it("includes period and scenario in params when they are set", async () => {
    const event = await clickFeature(
      `l = FakeFeatureLayer("ds_wards", "ward-makadara", "2030", "baseline")\nroot = GeoMap([0, 20], 3, "light", [l])`,
    );
    expect(event.type).toBe("geo.select");
    expect(event.params).toStrictEqual({
      dataset: "ds_wards",
      feature_id: "ward-makadara",
      period: "2030",
      scenario: "baseline",
    });
    expect(event.humanFriendlyMessage).toBe("Selected ward-makadara");
  });
});
