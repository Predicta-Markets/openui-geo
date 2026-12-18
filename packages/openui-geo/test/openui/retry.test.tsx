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

import { GeoProvider, useLayerData } from "../../src/core";
import { registerGeoChild } from "../../src/openui/children";
import { defineGeoMap } from "../../src/openui/GeoMap";

const Layer = defineComponent({
  name: "RetryLayer",
  props: z.object({ data: z.string() }),
  description: "layer",
  component: ({ props }) => {
    useLayerData(`l-${props.data}`, "RetryLayer", props.data);
    return null;
  },
});
registerGeoChild(Layer, "layer");
const library = createLibrary({ components: [defineGeoMap(), Layer], root: "GeoMap" });

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

describe("Ask again", () => {
  it("sends a geo.retry action with the component and dataset", async () => {
    const fetchImpl = async () =>
      new Response(JSON.stringify({ error: { code: "dataset_not_found", message: "No dataset ghost" } }), {
        status: 404,
        headers: { "content-type": "application/json" },
      });
    const onAction = vi.fn();
    const host = document.createElement("div");
    document.body.append(host);
    await act(async () => {
      createRoot(host).render(
        createElement(
          GeoProvider,
          { endpoint: "http://geo.test", fetch: fetchImpl as typeof fetch },
          createElement(Renderer, {
            response: `l = RetryLayer("ghost")\nroot = GeoMap([0, 20], 3, "light", [l])`,
            library,
            onAction,
          }),
        ),
      );
    });
    const ask = [...host.querySelectorAll("button")].find((b) => b.textContent === "Ask again")!;
    expect(ask).toBeDefined();
    await act(async () => ask.click());
    expect(onAction).toHaveBeenCalledTimes(1);
    expect(onAction.mock.calls[0]![0]).toMatchObject({
      type: "geo.retry",
      params: { component: "RetryLayer", dataset: "ghost" },
    });
  });
});
