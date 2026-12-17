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
    show(`t = Table("x")\nroot = GeoMap([0, 20], 3, "light", [t])`, (e) => errors.push(e));
    // OpenUI 1.3.0 wording when the children slot names no component (nothing registered yet).
    // Once layers are registered the slot admits several components and OpenUI leaves it
    // unchecked; GeoMap then reports the problem itself (see geomap-schema.test.tsx).
    expect(errors.flat()[0]).toMatchObject({ code: "type-mismatch", path: "/children/0" });
    expect(errors.flat()[0]?.message).toContain('"Table"');
  });
});
