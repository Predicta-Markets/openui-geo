// @vitest-environment jsdom
// The Projected tag on GeoMap: one overlay at the top centre, shown only while a visible layer is
// projected. It must take no space: the map container and the zoom stack keep their place.
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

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
    once = vi.fn();
  },
  Popup: class {},
}));
vi.mock("@deck.gl/mapbox", () => ({
  MapboxOverlay: class {
    setProps = vi.fn();
  },
}));

import { GeoMap } from "./GeoMap";
import { useRegisterLayer, useReportLayerStatus, type LayerStatus } from "./layer-registry";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  document.body.innerHTML = "";
});

/** A deck layer (no MapLibre calls) with a projected flag and an optional status. */
function Layer({ projected, visible, status }: { projected?: boolean; visible?: boolean; status?: LayerStatus["status"] }) {
  useRegisterLayer({
    id: "change",
    kind: "deck",
    style: { visible },
    meta: projected === undefined ? undefined : { projected },
    create: () => null,
  });
  useReportLayerStatus("change", status ? { status } : undefined);
  return null;
}

function mount(layer: Parameters<typeof Layer>[0] | null): HTMLElement {
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  act(() => {
    root!.render(createElement(GeoMap, { height: 420 }, layer ? createElement(Layer, layer) : null));
  });
  return host;
}

/** The parts of the map layout the tag must not move. */
function layoutOf(host: HTMLElement) {
  const card = host.firstElementChild as HTMLElement;
  const container = card.children[0] as HTMLElement;
  const zoom = card.children[1] as HTMLElement;
  return {
    card: card.getAttribute("style"),
    container: container.getAttribute("style"),
    zoom: zoom.getAttribute("style"),
    zoomButtons: [...zoom.querySelectorAll("button")].map((b) => b.getAttribute("style")),
  };
}

const tag = (host: HTMLElement) => host.querySelector('[aria-label="Projected values"]');

describe("GeoMap Projected tag", () => {
  it("renders no extra DOM when nothing is projected", () => {
    const host = mount({ projected: false });
    expect(tag(host)).toBeNull();
    expect(host.textContent).not.toContain("Projected");
  });

  it("shows the tag at the top centre of the map, and nothing else moves", () => {
    const before = layoutOf(mount(null));
    document.body.innerHTML = "";
    root = undefined;
    const host = mount({ projected: true });
    const el = tag(host)!;
    expect(el.textContent).toBe("Projected");
    const wrapper = el.parentElement as HTMLElement;
    expect(wrapper.style.left).toBe("50%");
    expect(wrapper.style.top).toBe("16px");
    expect(wrapper.style.right).toBe("");
    expect(wrapper.style.pointerEvents).toBe("none");
    expect(layoutOf(host)).toEqual(before);
  });

  it("is hidden when the projected layer is hidden, and comes back when it is shown", () => {
    const host = mount({ projected: true, visible: false });
    expect(tag(host)).toBeNull();
    act(() => root!.render(createElement(GeoMap, { height: 420 }, createElement(Layer, { projected: true, visible: true }))));
    expect(tag(host)).not.toBeNull();
  });

  it("is hidden when the projected layer has failed", () => {
    const host = mount({ projected: true, status: "error" });
    expect(tag(host)).toBeNull();
  });
});
