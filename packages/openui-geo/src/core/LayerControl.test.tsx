// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

vi.mock("maplibre-gl", () => ({
  Map: class {
    zoomIn = vi.fn();
    zoomOut = vi.fn();
    addControl = vi.fn();
    remove = vi.fn();
    getLayer = vi.fn();
    jumpTo = vi.fn();
    setStyle = vi.fn();
    once = vi.fn();
    on = vi.fn();
    off = vi.fn();
    getZoom = vi.fn(() => 2);
    getStyle = vi.fn(() => ({ layers: [] }));
  },
}));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap } from "./GeoMap";
import { GeoProvider } from "./provider";
import { useGeoMapContext, useRegisterLayer, type LayerRegistry, type LayerStyle } from "./layer-registry";
import { LayerControl, type LayerControlProps } from "./LayerControl";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  document.body.innerHTML = "";
});

/** A deck layer with no drawing: the control only needs the stack and the registry. */
function Layer({ id, style }: { id: string; style?: LayerStyle }) {
  useRegisterLayer({ id, kind: "deck", style, create: () => null });
  return null;
}
let registry: LayerRegistry | undefined;
function Probe() {
  registry = useGeoMapContext().registry;
  return null;
}

/** Layers bottom to top: `base`, `change_by_ward`, `ward_boundaries`. */
const LAYERS = [
  { id: "base" },
  { id: "change_by_ward" },
  { id: "ward_boundaries" },
];

function mount(layers: { id: string; style?: LayerStyle }[] = LAYERS, control: LayerControlProps = {}) {
  const fetch = vi.fn(async () => new Response("{}"));
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  act(() =>
    root!.render(
      createElement(
        GeoProvider,
        { endpoint: "http://geo.test", fetch: fetch as unknown as typeof globalThis.fetch },
        createElement(
          GeoMap,
          null,
          ...layers.map((l) => createElement(Layer, { key: l.id, ...l })),
          createElement(LayerControl, { key: "control", ...control }),
          createElement(Probe, { key: "probe" }),
        ),
      ),
    ),
  );
  return { host, fetch };
}

const q = (host: HTMLElement, label: string) => host.querySelector<HTMLElement>(`[aria-label="${label}"]`)!;
const row = (host: HTMLElement, label: string) => q(host, label).closest("li")!;

/** Sets a range input the way a user's drag does, so React sees the change. */
function setRange(el: HTMLInputElement, value: number) {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  setter.call(el, String(value));
  el.dispatchEvent(new Event("input", { bubbles: true }));
}

const ids = () => registry!.stack().map((s) => s.id);

// The provider also reads /v1/version once per endpoint; these tests count the data calls only.
const dataCalls = (f: { mock: { calls: unknown[][] } }) =>
  f.mock.calls.filter((c) => !String(c[0]).endsWith("/v1/version"));
describe("LayerControl", () => {
  it("lists the layers top first, with names derived from the ids", () => {
    const { host } = mount();
    const labels = [...host.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')].map((c) => c.getAttribute("aria-label"));
    expect(labels).toEqual(["Show ward boundaries", "Show change by ward", "Show base"]);
    expect(host.textContent).toContain("Change by ward");
    expect(q(host, "Opacity of change by ward")).toBeTruthy();
    expect(host.textContent).toContain("Top of the list draws on top");
  });

  it("toggles and fades a layer locally, without a request", () => {
    const { host, fetch } = mount();
    act(() => q(host, "Show change by ward").click());
    expect(registry!.effective("change_by_ward")?.visible).toBe(false);
    expect((q(host, "Show change by ward") as HTMLInputElement).checked).toBe(false);
    act(() => setRange(q(host, "Opacity of change by ward") as HTMLInputElement, 40));
    expect(registry!.effective("change_by_ward")?.opacity).toBeCloseTo(0.4);
    expect(q(host, "Opacity of change by ward").closest("li")!.textContent).toContain("40%");
    expect(dataCalls(fetch)).toHaveLength(0);
  });

  it("moves a layer down with the keyboard-operable button", () => {
    const { host, fetch } = mount();
    act(() => q(host, "Move change by ward down").click());
    expect(ids()).toEqual(["change_by_ward", "base", "ward_boundaries"]);
    expect(dataCalls(fetch)).toHaveLength(0);
  });

  it("disables a move that would not change anything, at the ends and at the band boundary", () => {
    const { host } = mount([{ id: "low", style: { beforeLabels: true } }, { id: "a" }, { id: "b" }]);
    // Bottom to top: low (lower band), a, b. Top-first panel: b, a, low.
    expect((q(host, "Move b up") as HTMLButtonElement).disabled).toBe(true);
    expect((q(host, "Move a down") as HTMLButtonElement).disabled).toBe(true);
    expect((q(host, "Move low up") as HTMLButtonElement).disabled).toBe(true);
    expect((q(host, "Move low down") as HTMLButtonElement).disabled).toBe(true);
    expect((q(host, "Move a up") as HTMLButtonElement).disabled).toBe(false);
    expect((q(host, "Move b down") as HTMLButtonElement).disabled).toBe(false);
  });

  it("stops a drag onto the other band at the boundary row", () => {
    const { host } = mount([{ id: "low", style: { beforeLabels: true } }, { id: "a" }, { id: "b" }]);
    const drag = row(host, "Show b");
    const target = row(host, "Show low");
    act(() => {
      drag.dispatchEvent(new Event("dragstart", { bubbles: true }));
    });
    act(() => {
      target.dispatchEvent(new Event("drop", { bubbles: true }));
    });
    expect(ids()).toEqual(["low", "b", "a"]);
  });

  it("does not offer reordering when allowReorder is false", () => {
    const { host } = mount(LAYERS, { allowReorder: false });
    expect(host.querySelector('button[aria-label^="Move"]')).toBeNull();
    expect(row(host, "Show base").draggable).toBe(false);
  });

  it("hides the opacity sliders when showOpacity is false", () => {
    const { host } = mount(LAYERS, { showOpacity: false });
    expect(host.querySelector('input[type="range"]')).toBeNull();
  });

  it("lists only the layers it is given", () => {
    const { host } = mount(LAYERS, { layers: ["base"] });
    expect(host.querySelectorAll('input[type="checkbox"]')).toHaveLength(1);
    expect(q(host, "Show base")).toBeTruthy();
  });
});
