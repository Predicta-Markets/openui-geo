// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import { GeoProvider } from "./provider";
import { LayerRegistry, GeoMapContext } from "./layer-registry";
import { RasterLayer, buildRasterBundle, rasterParams, type RasterLayerProps } from "./RasterLayer";
import type { TileJson } from "./tilejson";

const rasterTileJson = JSON.parse(
  readFileSync(join(__dirname, "../../../../testdata/tilejson/rainfall.json"), "utf8"),
) as TileJson;

const base: RasterLayerProps = {
  id: "rain",
  dataset: "ds_rain",
  colormap: "blues",
  range: [0, 100],
  units: "mm",
};

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  document.body.innerHTML = "";
});

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

/** Renders one RasterLayer against a registry (no map) and a fake geo-server; returns both. */
async function render(props: Partial<RasterLayerProps>, fetchImpl: (url: string) => Response) {
  const registry = new LayerRegistry();
  const requests: string[] = [];
  const fetch = async (input: RequestInfo | URL) => {
    const url = String(input);
    requests.push(url);
    return fetchImpl(url);
  };
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(
      createElement(
        GeoProvider,
        { endpoint: "http://geo.test", fetch: fetch as typeof globalThis.fetch },
        createElement(
          GeoMapContext.Provider,
          { value: { registry, map: null } },
          createElement(RasterLayer, { ...base, ...props } as RasterLayerProps),
        ),
      ),
    );
  });
  await act(async () => new Promise<void>((r) => setTimeout(r, 0)));
  return { registry, requests };
}

const rasterDataset = () => json({ id: "ds_rain", name: "Rainfall", kind: "raster" });

describe("buildRasterBundle", () => {
  it("builds one raster source from the TileJSON and one raster layer under it", () => {
    const b = buildRasterBundle(base, rasterTileJson);
    expect(Object.keys(b.sources)).toEqual(["rain"]);
    expect(b.sources.rain).toMatchObject({ type: "raster", tileSize: 256, tiles: rasterTileJson.tiles });
    expect(b.layers).toEqual([{ id: "rain-raster", type: "raster", source: "rain" }]);
  });

  it("carries the colormap, range and units as the layer's legend meta", () => {
    const b = buildRasterBundle(base, rasterTileJson);
    expect(b.meta).toEqual({ kind: "raster", colormap: "blues", range: [0, 100], units: "mm" });
  });

  it("leaves units out of the meta when the layer has none", () => {
    const b = buildRasterBundle({ ...base, units: undefined }, rasterTileJson);
    expect(b.meta).not.toHaveProperty("units");
  });
});

describe("rasterParams", () => {
  it("sends the colormap and the range in plain decimals, and the expression when set", () => {
    expect(rasterParams({ ...base, range: [1e-7, 1600] })).toEqual({ colormap: "blues", rescale: "0.0000001,1600" });
    expect(rasterParams({ ...base, bandExpression: "b1 * 0.5" })).toMatchObject({ expression: "b1 * 0.5" });
  });
});

describe("RasterLayer", () => {
  it("requests the TileJSON with its params and reports ready with the raster meta", async () => {
    const { registry, requests } = await render({}, (url) =>
      url.endsWith("/v1/datasets/ds_rain") ? rasterDataset() : json(rasterTileJson),
    );
    const tiles = requests.find((u) => u.includes("/v1/tiles/"));
    expect(tiles).toBeDefined();
    const q = new URL(tiles!).searchParams;
    expect(q.get("colormap")).toBe("blues");
    expect(q.get("rescale")).toBe("0,100");
    expect(registry.statuses().get("rain")).toMatchObject({ status: "ready", component: "RasterLayer" });
    expect(registry.metas().get("rain")).toMatchObject({ kind: "raster", colormap: "blues" });
  });

  it("reports a readable error when the dataset is not a raster", async () => {
    const { registry, requests } = await render({}, (url) =>
      url.endsWith("/v1/datasets/ds_rain")
        ? json({ id: "ds_rain", name: "Wards", kind: "vector" })
        : json(rasterTileJson),
    );
    const status = registry.statuses().get("rain");
    expect(status?.status).toBe("error");
    expect(status?.error?.message).toContain("RasterLayer needs a raster dataset");
    expect(status?.error?.message).toContain("vector");
    expect(requests.length).toBeGreaterThan(0);
  });

  it("reports the server's 400 message as a layer error", async () => {
    const serverMessage = "Rescale minimum must be below the maximum.";
    const { registry } = await render({ range: [0, 100] }, (url) =>
      url.endsWith("/v1/datasets/ds_rain")
        ? rasterDataset()
        : json({ error: { code: "invalid_request", message: serverMessage } }, 400),
    );
    const status = registry.statuses().get("rain");
    expect(status).toMatchObject({
      status: "error",
      component: "RasterLayer",
      error: { message: serverMessage, httpStatus: 400 },
    });
  });

  it("reports a non-finite range as a layer error instead of throwing, and asks for no tiles", async () => {
    const { registry, requests } = await render({ range: [0, Number.POSITIVE_INFINITY] }, (url) =>
      url.endsWith("/v1/datasets/ds_rain") ? rasterDataset() : json(rasterTileJson),
    );
    expect(registry.statuses().get("rain")).toMatchObject({
      status: "error",
      component: "RasterLayer",
      error: { message: "Range values must be finite numbers" },
    });
    expect(requests.some((u) => u.includes("/v1/tiles/"))).toBe(false);
  });
});
