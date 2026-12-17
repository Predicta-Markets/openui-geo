import { tableFromArrays, tableToIPC } from "apache-arrow";
import { describe, expect, it, vi } from "vitest";
import { createGeoClient } from "./client";
import { GeoError } from "./errors";
import { datasetRowsSql } from "./sql";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

// Vitest runs from the package directory (pnpm -C packages/openui-geo).
const top5 = JSON.parse(
  readFileSync(resolve(process.cwd(), "../../testdata/rows/ward_top5_rows.json"), "utf8"),
) as { rows: unknown[] };

const jsonRes = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

describe("geo client", () => {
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

describe("geo client rows", () => {
  it("posts format json and returns row objects from the recorded response", async () => {
    const f = vi.fn(async () => jsonRes(top5));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    const rows = await c.rows("SELECT ward_name FROM ds_wards LIMIT 5", ["ds_wards"], { limit: 5 });
    expect(rows).toHaveLength(5);
    expect(rows[0]).toMatchObject({ feature_id: "ward-embakasi-north", change: 0.41 });
    const [url, init] = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("http://x/v1/query");
    expect(JSON.parse(init.body as string)).toStrictEqual({
      sql: "SELECT ward_name FROM ds_wards LIMIT 5",
      datasets: ["ds_wards"],
      format: "json",
      limit: 5,
    });
  });

  it("accepts a bare array of rows", async () => {
    const c = createGeoClient({ endpoint: "http://x", fetch: (async () => jsonRes([{ a: 1 }])) as never });
    expect(await c.rows("select 1", [])).toStrictEqual([{ a: 1 }]);
  });

  it("rejects a body that is not rows", async () => {
    const c = createGeoClient({ endpoint: "http://x", fetch: (async () => jsonRes({ rows: "nope" })) as never });
    await expect(c.rows("select 1", [])).rejects.toMatchObject({ code: "invalid_response" });
  });

  it("maps each query error code from the server", async () => {
    for (const code of ["query_rejected", "dataset_not_found", "dataset_forbidden", "query_timeout", "row_limit"]) {
      const c = createGeoClient({
        endpoint: "http://x",
        fetch: (async () => jsonRes({ error: { code, message: `server said ${code}` } }, 400)) as never,
      });
      const e = await c.rows("select 1", []).catch((err) => err);
      expect(e).toBeInstanceOf(GeoError);
      expect(e).toMatchObject({ code, status: 400 });
    }
  });

  it("keys the cache by format and limit, so a different limit sends a new request", async () => {
    const f = vi.fn(async () => jsonRes(top5));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await c.rows("select 1", ["ds_a"], { limit: 5 });
    await c.rows("select 1", ["ds_a"], { limit: 5 });
    expect(f).toHaveBeenCalledTimes(1);
    await c.rows("select 1", ["ds_a"], { limit: 10 });
    expect(f).toHaveBeenCalledTimes(2);
  });

  it("refuses a dataset ID that is not ds_ and never calls fetch", async () => {
    const f = vi.fn(async () => jsonRes(top5));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    const hostile = 'ds_x"; DROP TABLE x; --';
    await expect(c.rows("select 1", [hostile])).rejects.toMatchObject({ code: "query_rejected" });
    expect(f).not.toHaveBeenCalled();
  });
});

describe("hostile identifiers never reach a request", () => {
  it("datasetRowsSql refuses a hostile column, sortBy and idField before any fetch", async () => {
    const f = vi.fn(async () => jsonRes(top5));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    const hostile = 'Ward"; DROP TABLE x; --';
    const base = { dataset: "ds_wards", columns: ["ward_name", "change"], limit: 5 };
    const attempts = [
      () => datasetRowsSql({ ...base, columns: [hostile] }),
      () => datasetRowsSql({ ...base, sortBy: hostile }),
      () => datasetRowsSql({ ...base, columns: ["ward_name", hostile] }),
      () => datasetRowsSql({ ...base, idField: hostile }),
      () => datasetRowsSql({ ...base, sortBy: "geometry" }),
      () => datasetRowsSql({ ...base, dataset: 'ds_x"; DROP TABLE x; --' }),
    ];
    for (const attempt of attempts) expect(attempt).toThrow();
    // Only a statement that passed the checks would reach the client; none did, so nothing was sent.
    expect(f).not.toHaveBeenCalled();
    expect(c).toBeDefined();
  });
});
