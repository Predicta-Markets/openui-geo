// @vitest-environment jsdom
// Two layers that read the same dataset (or the same TileJSON) make one request between them.
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { GeoProvider } from "./provider";
import { useDataset, useTileJson } from "./hooks";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  document.body.innerHTML = "";
});

const json = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });

function Reader({ dataset }: { dataset: string }) {
  useDataset(dataset);
  useTileJson(dataset);
  return null;
}

describe("client de-duplication", () => {
  it("fetches a dataset and its TileJSON once for two layers that read the same dataset", async () => {
    const fetch = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith("/v1/datasets/ds_wards")) return json({ id: "ds_wards", name: "Wards", kind: "vector" });
      if (url.endsWith("/v1/tiles/ds_wards.json")) return json({ tiles: [], vector_layers: [] });
      return json({ error: { code: "not_found", message: "no" } });
    });
    const host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    await act(async () => {
      root!.render(
        createElement(
          GeoProvider,
          { endpoint: "http://geo.test", fetch: fetch as unknown as typeof globalThis.fetch },
          createElement(Reader, { key: "a", dataset: "ds_wards" }),
          createElement(Reader, { key: "b", dataset: "ds_wards" }),
        ),
      );
    });
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    const urls = fetch.mock.calls.map((c) => String(c[0]));
    expect(urls.filter((u) => u.endsWith("/v1/datasets/ds_wards"))).toHaveLength(1);
    expect(urls.filter((u) => u.endsWith("/v1/tiles/ds_wards.json"))).toHaveLength(1);
  });
});
