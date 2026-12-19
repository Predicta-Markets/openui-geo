// @vitest-environment jsdom
// GeoMap's controlled camera: `view` moves the map, `onMove` reports only the user's moves, and a
// controlled view that matches the live camera does not snap the map back.
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  class FakeMap {
    center: { lng: number; lat: number };
    zoom: number;
    jumps: { center: [number, number]; zoom: number }[] = [];
    private moveListeners: (() => void)[] = [];
    /** As MapLibre: the map starts at the centre and zoom it was created with. */
    /** The options the map was created with, and whether rotation was turned off on each handler. */
    opts: Record<string, unknown>;
    rotationOff = { touch: false, keyboard: false };
    touchZoomRotate = { disableRotation: () => (this.rotationOff.touch = true) };
    keyboard = { disableRotation: () => (this.rotationOff.keyboard = true) };
    constructor(opts: { center: [number, number]; zoom: number }) {
      this.opts = opts;
      this.center = { lng: opts.center[0], lat: opts.center[1] };
      this.zoom = opts.zoom;
      maps.push(this);
    }
    addControl() {}
    remove() {}
    once() {}
    on(ev: string, fn: () => void) {
      if (ev === "move") this.moveListeners.push(fn);
    }
    off(ev: string, fn: () => void) {
      if (ev === "move") this.moveListeners = this.moveListeners.filter((f) => f !== fn);
    }
    getCenter() {
      return this.center;
    }
    getZoom() {
      return this.zoom;
    }
    getStyle() {
      return { layers: [] };
    }
    /** As MapLibre: jumpTo moves the camera and fires `move` synchronously. */
    jumpTo(opts: { center: [number, number]; zoom: number }) {
      this.jumps.push({ center: opts.center, zoom: opts.zoom });
      this.center = { lng: opts.center[0], lat: opts.center[1] };
      this.zoom = opts.zoom;
      this.moveListeners.forEach((fn) => fn());
    }
    /** A user drag or zoom: the camera moves and `move` fires. */
    userMove(center: [number, number], zoom: number) {
      this.center = { lng: center[0], lat: center[1] };
      this.zoom = zoom;
      this.moveListeners.forEach((fn) => fn());
    }
    setStyle() {}
    getLayer() {
      return undefined;
    }
    getSource() {
      return undefined;
    }
    addLayer() {}
    removeLayer() {}
    addSource() {}
    removeSource() {}
    moveLayer() {}
    setFilter() {}
  }
  return { maps, FakeMap };
});

vi.mock("maplibre-gl", () => ({ Map: fake.FakeMap, Popup: class {} }));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap, type MapView } from "./GeoMap";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  fake.maps.length = 0;
  document.body.innerHTML = "";
});

function render(el: ReturnType<typeof createElement>) {
  const container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
  act(() => root!.render(el));
  return root;
}

describe("GeoMap controlled view", () => {
  it("moves the map to a controlled view and reports a user move, without echoing a programmatic one", () => {
    const seen: MapView[] = [];
    const onMove = (v: MapView) => seen.push(v);
    render(createElement(GeoMap, { view: { center: [10, 5], zoom: 4 }, onMove }));
    const map = fake.maps[0]!;
    // The first render draws the view the map was created with; no jump is needed.
    expect(map.center).toEqual({ lng: 10, lat: 5 });
    expect(map.jumps).toHaveLength(0);

    // A user drag reports the new camera once.
    map.userMove([12, 6], 4.5);
    expect(seen).toEqual([{ center: [12, 6], zoom: 4.5 }]);

    // A new controlled view from the parent moves the map, and that jump is not reported back.
    act(() => root!.render(createElement(GeoMap, { view: { center: [30, -1], zoom: 7 }, onMove })));
    expect(map.jumps).toEqual([{ center: [30, -1], zoom: 7 }]);
    expect(seen).toHaveLength(1);
  });

  it("does not jump again when the parent re-renders with the same view during a move", () => {
    const onMove = vi.fn();
    render(createElement(GeoMap, { view: { center: [0, 0], zoom: 3 }, onMove }));
    const map = fake.maps[0]!;
    map.userMove([1, 1], 3.2);
    // The parent is still holding the old view; a re-render with it must not snap the map back.
    act(() => root!.render(createElement(GeoMap, { view: { center: [0, 0], zoom: 3 }, onMove })));
    expect(map.jumps).toHaveLength(0);
    expect(map.center).toEqual({ lng: 1, lat: 1 });
    expect(onMove).toHaveBeenCalledTimes(1);
  });

  it("stops the loop when a parent echoes each user move back as the view", () => {
    let view: MapView = { center: [0, 0], zoom: 3 };
    const onMove = vi.fn((next: MapView) => {
      view = next;
      act(() => root!.render(createElement(GeoMap, { view, onMove })));
    });
    render(createElement(GeoMap, { view, onMove }));
    const map = fake.maps[0]!;
    map.userMove([2, 2], 4);
    expect(onMove).toHaveBeenCalledTimes(1);
    expect(map.jumps).toHaveLength(0);
  });

  it("does not move back when the parent echoes an older user move after a newer one", () => {
    let view: MapView = { center: [0, 0], zoom: 3 };
    const onMove = vi.fn((next: MapView) => {
      view = next;
    });
    render(createElement(GeoMap, { view, onMove }));
    const map = fake.maps[0]!;
    // Two moves before the parent renders: its state is stale by the time the echoes arrive.
    map.userMove([1, 0], 3);
    map.userMove([2, 0], 3);
    act(() => root!.render(createElement(GeoMap, { view: { center: [1, 0], zoom: 3 }, onMove })));
    act(() => root!.render(createElement(GeoMap, { view: { center: [2, 0], zoom: 3 }, onMove })));
    expect(map.jumps).toHaveLength(0);
    expect(map.center).toEqual({ lng: 2, lat: 0 });
  });

  it("turns off rotate and tilt for a controlled view, and leaves them on otherwise", () => {
    render(createElement(GeoMap, { view: { center: [0, 0], zoom: 3 }, onMove: vi.fn() }));
    const controlled = fake.maps[0]!;
    expect(controlled.opts).toMatchObject({ dragRotate: false, pitchWithRotate: false, touchPitch: false, maxPitch: 0 });
    expect(controlled.rotationOff).toEqual({ touch: true, keyboard: true });
    act(() => root!.unmount());
    root = undefined;

    render(createElement(GeoMap, { center: [0, 0], zoom: 3 }));
    const free = fake.maps[1]!;
    expect(free.opts).not.toHaveProperty("dragRotate");
    expect(free.opts).not.toHaveProperty("maxPitch");
    expect(free.rotationOff).toEqual({ touch: false, keyboard: false });
  });

  it("keeps the uncontrolled center and zoom props working", () => {
    render(createElement(GeoMap, { center: [5, 5], zoom: 6 }));
    const map = fake.maps[0]!;
    expect(map.center).toEqual({ lng: 5, lat: 5 });
    act(() => root!.render(createElement(GeoMap, { center: [8, 8], zoom: 6 })));
    expect(map.jumps).toEqual([{ center: [8, 8], zoom: 6 }]);
  });
});
