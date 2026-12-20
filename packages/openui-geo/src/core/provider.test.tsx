// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { GeoProvider, useDataset, useQuery } from "./index";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

const jsonRes = (b: unknown, status = 200) =>
  new Response(JSON.stringify(b), { status, headers: { "content-type": "application/json" } });
const flush = () => act(async () => { await new Promise((r) => setTimeout(r, 0)); });

let host: HTMLDivElement | undefined;
afterEach(() => {
  host?.remove();
  host = undefined;
});

function mount(node: React.ReactElement) {
  host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(node));
  return { root, host };
}

function Q({ sql }: { sql: string }) {
  const r = useQuery(sql, ["a"]);
  return createElement("span", { "data-s": r.status, "data-e": r.error?.code ?? "" });
}
function D({ id }: { id: string }) {
  const r = useDataset(id);
  return createElement("span", { "data-s": r.status, "data-e": r.error?.code ?? "" });
}
// The provider also reads /v1/version once per endpoint; these tests count the data calls only.
const dataCalls = (f: { mock: { calls: unknown[][] } }) =>
  f.mock.calls.filter((c) => !String(c[0]).endsWith("/v1/version"));
const status = (h: HTMLElement) => Array.from(h.querySelectorAll("span")).map((s) => s.dataset.s);

describe("GeoProvider", () => {
  it("loads, succeeds and shares one request across components", async () => {
    const f = vi.fn(async () => jsonRes({ n: 1 }));
    const { host } = mount(
      createElement(GeoProvider, { endpoint: "http://x", fetch: f as never },
        createElement(Q, { sql: "select 1" }), createElement(Q, { sql: "select  1;" })),
    );
    expect(status(host)).toEqual(["loading", "loading"]);
    await flush();
    expect(status(host)).toEqual(["success", "success"]);
    expect(dataCalls(f)).toHaveLength(1);
  });

  it("reports errors", async () => {
    const f = async () => jsonRes({ error: { code: "not_found", message: "x" } }, 404);
    const { host } = mount(
      createElement(GeoProvider, { endpoint: "http://x", fetch: f as never }, createElement(D, { id: "z" })),
    );
    await flush();
    expect(host.querySelector("span")?.dataset).toMatchObject({ s: "error", e: "not_found" });
  });

  it("refetches after an endpoint change", async () => {
    const f = vi.fn(async () => jsonRes({ n: 1 }));
    const el = (endpoint: string) =>
      createElement(GeoProvider, { endpoint, fetch: f as never }, createElement(D, { id: "a" }));
    const { root } = mount(el("http://x"));
    await flush();
    act(() => root.render(el("http://y")));
    await flush();
    expect(dataCalls(f)).toHaveLength(2);
    expect(dataCalls(f).map((c) => String(c[0]))).toEqual(["http://x/v1/datasets/a", "http://y/v1/datasets/a"]);
  });

  it("throws outside a provider", () => {
    const spy = vi.spyOn(console, "error").mockImplementation(() => {});
    expect(() => mount(createElement(D, { id: "a" }))).toThrow(/GeoProvider/);
    spy.mockRestore();
  });
});
