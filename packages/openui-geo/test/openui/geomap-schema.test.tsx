// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { createLibrary, defineComponent, Renderer, type OpenUIError } from "@openuidev/react-lang";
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

import { registerGeoChild } from "../../src/openui/children";
import { defineGeoMap } from "../../src/openui/GeoMap";

const Layer = defineComponent({
  name: "TestLayer",
  props: z.object({ data: z.string() }),
  description: "layer",
  component: () => null,
});
const Control = defineComponent({
  name: "TestControl",
  props: z.object({ label: z.string() }),
  description: "control",
  component: () => null,
});
const Table = defineComponent({
  name: "Table",
  props: z.object({ title: z.string() }),
  description: "table",
  component: () => null,
});
// A layer with an id, as VectorLayer and PointLayer have, so the duplicate-id check has something to read.
const IdLayer = defineComponent({
  name: "IdLayer",
  props: z.object({ id: z.string(), dataset: z.string() }),
  description: "layer with id",
  component: () => null,
});
registerGeoChild(Layer, "layer");
registerGeoChild(IdLayer, "layer");
registerGeoChild(Control, "control");
const GeoMap = defineGeoMap();
const library = createLibrary({ components: [GeoMap, Layer, IdLayer, Control, Table], root: "GeoMap" });

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

/** Everything the user would see go wrong: OpenUI's own errors plus the map's alert text. */
function errorsFor(response: string): string[] {
  const seen: OpenUIError[][] = [];
  const host = document.createElement("div");
  document.body.append(host);
  act(() =>
    createRoot(host).render(
      createElement(Renderer, { response, library, onError: (e) => seen.push(e) }),
    ),
  );
  const alert = host.querySelector('[role="alert"]')?.textContent;
  host.remove();
  return [...seen.flat().map((e) => e.message), ...(alert ? [alert] : [])];
}

const layers = (n: number) =>
  Array.from({ length: n }, (_, i) => `l${i} = TestLayer("ds_${i}")`).join("\n");
const names = (n: number) => Array.from({ length: n }, (_, i) => `l${i}`).join(", ");

describe("GeoMap schema", () => {
  it("accepts layers and controls", () => {
    const errs = errorsFor(
      `${layers(2)}\nc = TestControl("x")\nroot = GeoMap([10, 50], 4, "dark", [${names(2)}, c])`,
    );
    expect(errs).toEqual([]);
  });

  it("takes centre, zoom, basemap, children in that order", () => {
    // The order the prompt signature lists. A model that lists them alphabetically (basemap
    // first) puts the centre into basemap and gets "basemap: Invalid option".
    expect(errorsFor(`root = GeoMap([10, 50], 4, "dark", [])`)).toEqual([]);
    const swapped = errorsFor(`root = GeoMap("dark", [10, 50], [], 4)`);
    expect(swapped.join(" ")).toContain("basemap");
  });

  it("accepts exactly 8 layers and rejects a ninth with a readable message", () => {
    expect(errorsFor(`${layers(8)}\nroot = GeoMap([0, 0], 2, "light", [${names(8)}])`)).toEqual([]);
    const errs = errorsFor(`${layers(9)}\nroot = GeoMap([0, 0], 2, "light", [${names(9)}])`);
    expect(errs.join(" ")).toContain("at most 8 layers");
  });

  it("does not count controls towards the cap", () => {
    const controls = Array.from({ length: 3 }, (_, i) => `c${i} = TestControl("x")`).join("\n");
    const errs = errorsFor(
      `${layers(8)}\n${controls}\nroot = GeoMap([0, 0], 2, "light", [${names(8)}, c0, c1, c2])`,
    );
    expect(errs).toEqual([]);
  });

  it("rejects a table inside the map and names it", () => {
    const errs = errorsFor(`t = Table("x")\nroot = GeoMap([0, 0], 2, "light", [t])`);
    expect(errs.join(" ")).toContain('"Table" cannot go inside a map');
  });

  it("rejects out-of-range centre, zoom and an unknown basemap", () => {
    expect(errorsFor(`root = GeoMap([200, 0], 2, "light", [])`)).not.toEqual([]);
    expect(errorsFor(`root = GeoMap([0, 95], 2, "light", [])`)).not.toEqual([]);
    expect(errorsFor(`root = GeoMap([0, 0], 30, "light", [])`)).not.toEqual([]);
    expect(errorsFor(`root = GeoMap([0, 0], 2, "https://evil.example/style.json", [])`)).not.toEqual([]);
  });

  it("rejects bad view props in the Zod schema itself", () => {
    expect(GeoMap.props.safeParse({ center: [200, 0] }).success).toBe(false);
    expect(GeoMap.props.safeParse({ center: [0, 0], zoom: 23 }).success).toBe(false);
    expect(GeoMap.props.safeParse({ basemap: "https://x.example/s.json" }).success).toBe(false);
    expect(GeoMap.props.safeParse({ center: [10, 50], zoom: 4, basemap: "dark" }).success).toBe(true);
  });

  it("keeps the placeholder out of the contract", () => {
    expect(JSON.stringify(library.toJSONSchema())).not.toContain("GeoChildPlaceholder");
  });

  it("rejects two layers that share an id and names it", () => {
    const errs = errorsFor(
      `a = IdLayer("same", "ds_wards")\nb = IdLayer("same", "ds_wards")\nroot = GeoMap([0, 0], 2, "light", [a, b])`,
    );
    expect(errs.join(" ")).toContain('Two layers share the id "same"');
  });

  it("accepts layers with different ids", () => {
    const errs = errorsFor(
      `a = IdLayer("one", "ds_wards")\nb = IdLayer("two", "ds_wards")\nroot = GeoMap([0, 0], 2, "light", [a, b])`,
    );
    expect(errs).toEqual([]);
  });
});
