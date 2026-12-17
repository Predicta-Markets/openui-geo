// @vitest-environment jsdom
import { act, createElement, StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const created: { zoomIn: () => void; zoomOut: () => void; remove: () => void }[] = [];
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
      created.push(this);
    }
  },
}));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap } from "./GeoMap";
import { useGeoMapLayers, useRegisterLayer } from "./layer-registry";
import { computeStack } from "./layer-stack";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
afterEach(() => {
  created.length = 0;
  document.body.innerHTML = "";
});

function mount(node: React.ReactElement) {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(node));
  return { host, root };
}

describe("GeoMap", () => {
  it("creates one map under StrictMode and removes the other on cleanup", () => {
    const { root } = mount(createElement(StrictMode, null, createElement(GeoMap)));
    const live = created.filter((m) => (m.remove as ReturnType<typeof vi.fn>).mock.calls.length === 0);
    expect(live).toHaveLength(1);
    act(() => root.unmount());
    expect(created.every((m) => (m.remove as ReturnType<typeof vi.fn>).mock.calls.length === 1)).toBe(true);
  });

  it("has labelled zoom buttons that drive the map", () => {
    const { host } = mount(createElement(GeoMap));
    const zin = host.querySelector<HTMLButtonElement>('button[aria-label="Zoom in"]')!;
    const zout = host.querySelector<HTMLButtonElement>('button[aria-label="Zoom out"]')!;
    act(() => zin.click());
    act(() => zout.click());
    expect(created[0]!.zoomIn).toHaveBeenCalledTimes(1);
    expect(created[0]!.zoomOut).toHaveBeenCalledTimes(1);
  });

  it("registers layers in child order, honours order, and unregisters on unmount", () => {
    let seen: string[] = [];
    const Probe = () => {
      const stack = useGeoMapLayers();
      useEffect(() => {
        seen = stack.map((s) => s.id);
      });
      return null;
    };
    const Layer = ({ id, order }: { id: string; order?: number }) => {
      useRegisterLayer({ id, kind: "deck", order, create: () => null });
      return null;
    };
    const tree = (ids: [string, number?][]) =>
      createElement(
        GeoMap,
        null,
        ...ids.map(([id, order]) => createElement(Layer, { key: id, id, order })),
        createElement(Probe, { key: "probe" }),
      );
    const { root } = mount(tree([["a"], ["b"], ["c"]]));
    expect(seen).toEqual(["a", "b", "c"]);
    act(() => root.render(tree([["a", 10], ["b"], ["c"]])));
    expect(seen).toEqual(["b", "c", "a"]);
    act(() => root.render(tree([["b"], ["c"]])));
    expect(seen).toEqual(["b", "c"]);
  });
});

describe("computeStack", () => {
  it("follows registration order and sets beforeId to the next MapLibre layer", () => {
    const stack = computeStack([
      { id: "fill", kind: "maplibre", seq: 0 },
      { id: "points", kind: "deck", seq: 1 },
      { id: "labels", kind: "maplibre", seq: 2 },
    ]);
    expect(stack.map((s) => s.id)).toEqual(["fill", "points", "labels"]);
    expect(stack.map((s) => s.beforeId)).toEqual(["labels", "labels", undefined]);
  });

  it("lets order override registration order", () => {
    const stack = computeStack([
      { id: "a", kind: "deck", seq: 0, order: 5 },
      { id: "b", kind: "deck", seq: 1 },
    ]);
    expect(stack.map((s) => s.id)).toEqual(["b", "a"]);
  });
});
