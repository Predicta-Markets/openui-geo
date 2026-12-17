import { tableFromArrays, tableToIPC } from "apache-arrow";
import { describe, expect, it, vi } from "vitest";
import { createGeoClient } from "./client";
import { GeoError } from "./errors";

const jsonRes = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

describe("geo client", () => {
  it("fetches the TileJSON with the bearer token and passes its tiles through unchanged", async () => {
    const tiles = ["https://tiles.example.test/v1/tiles/ds_wards/{z}/{x}/{y}?exp=1&host=h&sig=s"];
    const f = vi.fn(async () => jsonRes({ tiles, vector_layers: [{ id: "wards", fields: {} }] }));
    const c = createGeoClient({ endpoint: "http://x/", token: "t1", fetch: f as never });
    const tj = await c.getTileJson("ds_wards");
    const [url, init] = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("http://x/v1/tiles/ds_wards.json");
    expect((init.headers as Record<string, string>).Authorization).toBe("Bearer t1");
    expect(tj.tiles).toEqual(tiles);
    expect(tj.tiles[0]).toBe(tiles[0]);
  });

  it("caches the TileJSON per dataset", async () => {
    const f = vi.fn(async () => jsonRes({ tiles: ["t"] }));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await c.getTileJson("ds_a");
    await c.getTileJson("ds_a");
    expect(f).toHaveBeenCalledTimes(1);
  });

  it("sends the bearer token and trims the endpoint slash", async () => {
    const f = vi.fn(async () => jsonRes({ id: "d1" }));
    const c = createGeoClient({ endpoint: "http://x/", token: "t1", fetch: f as never });
    await c.getDataset("d1");
    const [url, init] = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("http://x/v1/datasets/d1");
    expect((init.headers as Record<string, string>).Authorization).toBe("Bearer t1");
  });

  it("awaits getToken per request", async () => {
    const f = vi.fn(async () => jsonRes({}));
    const getToken = vi.fn(async () => "fresh");
    const c = createGeoClient({ endpoint: "http://x", getToken, fetch: f as never });
    await c.getBrief("d1", "full");
    const [url, init] = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("http://x/v1/datasets/d1/brief?detail=full");
    expect((init.headers as Record<string, string>).Authorization).toBe("Bearer fresh");
  });

  it("maps server errors, non-JSON errors and network failures", async () => {
    const mk = (f: unknown) => createGeoClient({ endpoint: "http://x", fetch: f as never });
    const e1 = await mk(async () => jsonRes({ error: { code: "not_found", message: "no" } }, 404))
      .getDataset("a")
      .catch((e) => e);
    expect(e1).toBeInstanceOf(GeoError);
    expect(e1).toMatchObject({ code: "not_found", message: "no", status: 404 });

    const e2 = await mk(async () => new Response("boom", { status: 500 })).getDataset("b").catch((e) => e);
    expect(e2).toMatchObject({ code: "invalid_response", status: 500 });

    const e3 = await mk(async () => new Response("", { status: 401 })).getDataset("c").catch((e) => e);
    expect(e3.code).toBe("unauthorized");

    const e4 = await mk(async () => {
      throw new TypeError("offline");
    })
      .getDataset("d")
      .catch((e) => e);
    expect(e4).toMatchObject({ code: "network" });
  });

  it("decodes Arrow responses to column arrays", async () => {
    const ipc = tableToIPC(tableFromArrays({ a: Float64Array.from([1, 2, 3]), b: Int32Array.from([4, 5, 6]) }), "stream");
    const f = vi.fn(
      async () =>
        new Response(ipc as unknown as BodyInit, {
          headers: { "content-type": "application/vnd.apache.arrow.stream" },
        }),
    );
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    const r = await c.query("select a, b from t", ["t"]);
    expect(r).toMatchObject({ numRows: 3 });
    const cols = (r as { columns: Record<string, ArrayLike<number>> }).columns;
    expect(Array.from(cols.a ?? [])).toEqual([1, 2, 3]);
    expect(Array.from(cols.b ?? [])).toEqual([4, 5, 6]);
    const init = (f.mock.calls[0] as unknown as [string, RequestInit])[1];
    expect(JSON.parse(init.body as string)).toEqual({ sql: "select a, b from t", datasets: ["t"] });
  });

  it("passes JSON query results through", async () => {
    const c = createGeoClient({ endpoint: "http://x", fetch: (async () => jsonRes({ rows: 1 })) as never });
    expect(await c.query("select 1", [])).toEqual({ json: { rows: 1 } });
  });

  it("de-duplicates identical calls", async () => {
    const f = vi.fn(async () => jsonRes({ rows: 1 }));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await Promise.all([c.query("select  1;", ["a", "b"]), c.query("select 1", ["b", "a"]), c.getDataset("a"), c.getDataset("a")]);
    expect(f).toHaveBeenCalledTimes(2);
    await c.query("select 2", []);
    expect(f).toHaveBeenCalledTimes(3);
  });

  it("builds the tilejson url without a request", () => {
    const f = vi.fn();
    const c = createGeoClient({ endpoint: "http://x/", fetch: f as never });
    expect(c.tileJsonUrl("d 1")).toBe("http://x/v1/tiles/d%201.json");
    expect(f).not.toHaveBeenCalled();
  });
});
