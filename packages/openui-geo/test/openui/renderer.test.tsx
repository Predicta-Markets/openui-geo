// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { defineComponent, Renderer, type OpenUIError } from "@openuidev/react-lang";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { z } from "zod";

const maps: { zoomIn: ReturnType<typeof vi.fn> }[] = [];
const idleFns: (() => void)[] = [];
vi.mock("maplibre-gl", () => ({
  Map: class {
    zoomIn = vi.fn();
    zoomOut = vi.fn();
    addControl = vi.fn();
    remove = vi.fn();
    jumpTo = vi.fn();
    setStyle = vi.fn();
    getLayer = vi.fn();
    on = vi.fn();
    off = vi.fn();
    getZoom = vi.fn(() => 2);
    getStyle = vi.fn(() => ({ layers: [] }));
    once = vi.fn((ev: string, fn: () => void) => {
      if (ev === "idle") idleFns.push(fn);
    });
    constructor() {
      maps.push(this);
    }
  },
}));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { geoLibrary } from "../../src/openui/index";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let host: HTMLDivElement | undefined;
afterEach(() => {
  host?.remove();
});

const Table = defineComponent({
  name: "Table",
  props: z.object({ title: z.string() }),
  description: "A table",
  component: () => createElement("table"),
});

function show(response: string, onError?: (e: OpenUIError[]) => void) {
  host = document.createElement("div");
  document.body.append(host);
  const library = geoLibrary({ components: [Table] });
  act(() =>
    createRoot(host!).render(createElement(Renderer, { response, library, onError })),
  );
  return host;
}

describe("GeoMap through the OpenUI Renderer", () => {
  it("renders a canned response with zoom buttons", () => {
    const h = show(`root = GeoMap([0, 20], 3, "light", [])`);
    expect(h.querySelector('button[aria-label="Zoom in"]')).not.toBeNull();
    expect(h.querySelector('button[aria-label="Zoom out"]')).not.toBeNull();
    expect(maps.length).toBeGreaterThan(0);
  });

  it("reports a table inside the map", () => {
    const errors: OpenUIError[][] = [];
    const h = show(`t = Table("x")\nroot = GeoMap([0, 20], 3, "light", [t])`, (e) => errors.push(e));
    // The geo layers are registered (VectorLayer, PointLayer), so the children slot admits several
    // components and OpenUI leaves it unchecked. GeoMap reports the problem itself, in its alert
    // (see geomap-schema.test.tsx).
    expect(h.querySelector('[role="alert"]')?.textContent).toContain('"Table" cannot go inside a map');
  });
});
