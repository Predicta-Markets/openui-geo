// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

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
  },
}));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap } from "./GeoMap";
import { useLayerData } from "./hooks";
import { useRegisterLayer } from "./layer-registry";
import { GeoProvider } from "./provider";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
afterEach(() => {
  idleFns.length = 0;
  document.body.innerHTML = "";
});

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

function TestLayer({ id, dataset }: { id: string; dataset: string }) {
  useRegisterLayer({ id, kind: "deck", create: () => ({ id }) });
  useLayerData(id, "TestLayer", dataset);
  return createElement("div", { "data-layer": id });
}

async function mount(fetchImpl: typeof fetch, onRetry?: (i: unknown) => void, datasets = ["ghost", "wards"]) {
  const host = document.createElement("div");
  document.body.append(host);
  await act(async () => {
    createRoot(host).render(
      createElement(
        GeoProvider,
        { endpoint: "http://geo.test", fetch: fetchImpl },
        createElement(GeoMap, { onRetry }, ...datasets.map((d) => createElement(TestLayer, { key: d, id: d, dataset: d }))),
      ),
    );
  });
  return host;
}

const server: typeof fetch = async (input) => {
  const url = String(input);
  if (url.endsWith("/ghost")) return json({ error: { code: "dataset_not_found", message: "No dataset ghost" } }, 404);
  return json({ id: "wards" });
};

describe("GeoMap loading", () => {
  it("shows the loading card until the first data arrives, then removes it", async () => {
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const host = await mount(async (i, init) => (await gate, server(i, init)), undefined, ["wards"]);
    expect(host.querySelector('[role="progressbar"]')).not.toBeNull();
    expect(host.textContent).toContain("Loading tiles from geo-server");
    expect(host.querySelector('button[aria-label="Zoom in"]')).not.toBeNull();
    await act(async () => release());
    expect(host.querySelector('[role="progressbar"]')).toBeNull();
  });

  it("also clears on the map's first idle event", async () => {
    const host = await mount(() => new Promise<Response>(() => {}), undefined, ["wards"]);
    expect(host.querySelector('[role="progressbar"]')).not.toBeNull();
    await act(async () => idleFns.forEach((f) => f()));
    expect(host.querySelector('[role="progressbar"]')).toBeNull();
  });
});

describe("GeoMap layer errors", () => {
  it("shows the server's message for an unknown dataset while other layers still render", async () => {
    const host = await mount(server);
    const alert = host.querySelector('[role="alert"]')!;
    expect(alert.textContent).toContain("One layer couldn't be drawn");
    expect(alert.textContent).toContain("TestLayer: No dataset ghost");
    expect(alert.textContent).toContain("The other layers on this map still render.");
    expect(host.querySelectorAll('[role="alert"]')).toHaveLength(1);
    expect(host.querySelector('[data-layer="wards"]')).not.toBeNull();
    expect(host.querySelector('[role="progressbar"]')).toBeNull();
  });

  it("fires onRetry with component and dataset, and toggles details", async () => {
    const onRetry = vi.fn();
    const host = await mount(server, onRetry);
    const buttons = [...host.querySelectorAll<HTMLButtonElement>('[role="alert"] button')];
    expect(buttons.map((b) => b.textContent)).toEqual(["Ask again", "Show details"]);
    act(() => buttons[0]!.click());
    expect(onRetry).toHaveBeenCalledWith({ component: "TestLayer", dataset: "ghost" });
    act(() => buttons[1]!.click());
    const text = host.querySelector('[role="alert"]')!.textContent!;
    expect(text).toContain("Code: dataset_not_found");
    expect(text).toContain("HTTP status: 404");
    expect(text).toContain("Dataset: ghost");
  });

  it("turns a throwing layer into an error card and keeps siblings", async () => {
    const Bad = () => {
      throw new Error("bad props");
    };
    const spy = vi.spyOn(console, "error").mockImplementation(() => {});
    const host = document.createElement("div");
    document.body.append(host);
    await act(async () => {
      createRoot(host).render(
        createElement(
          GeoMap,
          null,
          createElement(Bad, { key: "b" }),
          createElement("p", { key: "ok", "data-ok": true }),
        ),
      );
    });
    spy.mockRestore();
    expect(host.querySelector('[role="alert"]')!.textContent).toContain("Bad: bad props");
    expect(host.querySelector("[data-ok]")).not.toBeNull();
  });
});
