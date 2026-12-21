import { tableFromArrays, tableToIPC } from "apache-arrow";
import { describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { decodeArrow } from "./arrow";
import { createGeoClient } from "./client";
import { GeoError } from "./errors";
import { datasetSql, queryBody } from "./query-contract";
import { datasetRowsSql } from "./sql";

vi.mock("./arrow", async (orig) => {
  const m = await orig<typeof import("./arrow")>();
  return { ...m, decodeArrow: vi.fn(m.decodeArrow) };
});

// Vitest runs from the package directory (pnpm -C packages/openui-geo).
const top5 = JSON.parse(
  readFileSync(join(process.cwd(), "../../testdata/rows/ward_top5_rows.json"), "utf8"),
) as { rows: unknown[] };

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

  it("sends raster params in the TileJSON URL", async () => {
    const f = vi.fn(async () => jsonRes({ tiles: ["t"] }));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await c.getTileJson("ds_rain", { colormap: "blues", rescale: "0,100", expression: "(b2-b1)/(b2+b1)" });
    const [url] = f.mock.calls[0] as unknown as [string];
    const parsed = new URL(url);
    expect(parsed.pathname).toBe("/v1/tiles/ds_rain.json");
    expect(parsed.searchParams.get("colormap")).toBe("blues");
    expect(parsed.searchParams.get("rescale")).toBe("0,100");
    expect(parsed.searchParams.get("expression")).toBe("(b2-b1)/(b2+b1)");
  });

  it("keeps two layers on one COG with different params in separate cache entries", async () => {
    const f = vi.fn(async (input: string) => jsonRes({ tiles: [input] }));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    const blues = await c.getTileJson("ds_rain", { colormap: "blues", rescale: "0,100" });
    const viridis = await c.getTileJson("ds_rain", { colormap: "viridis", rescale: "0,100" });
    const again = await c.getTileJson("ds_rain", { colormap: "blues", rescale: "0,100" });
    expect(f).toHaveBeenCalledTimes(2);
    expect(blues.tiles[0]).toContain("colormap=blues");
    expect(viridis.tiles[0]).toContain("colormap=viridis");
    expect(again).toBe(blues);
  });

  it("requests the bare path when no params are given, as before", async () => {
    const f = vi.fn(async () => jsonRes({ tiles: ["t"] }));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await c.getTileJson("ds_rain");
    await c.getTileJson("ds_rain", {});
    expect(f).toHaveBeenCalledTimes(1);
    expect((f.mock.calls[0] as unknown as [string])[0]).toBe("http://x/v1/tiles/ds_rain.json");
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
    expect(JSON.parse(init.body as string)).toEqual({ sql: "select a, b from t", datasets: ["t"], format: "arrow" });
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

  it("sends format arrow and leaves out an empty datasets list", async () => {
    const f = vi.fn(async () => jsonRes({ ok: 1 }));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await c.query("select 1", []);
    const body = JSON.parse((f.mock.calls[0] as unknown as [string, RequestInit])[1].body as string);
    expect(body).toEqual({ sql: "select 1", format: "arrow" });
    expect(body).not.toHaveProperty("datasets");
  });

  it("builds the exact SQL for a dataset ID and sends only that ID in datasets", async () => {
    const sql = datasetSql("ds_stages_sample");
    expect(sql).toBe("SELECT * FROM ds_stages_sample");
    const f = vi.fn(async () => jsonRes({}));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await c.query(sql, ["ds_stages_sample"]);
    const body = JSON.parse((f.mock.calls[0] as unknown as [string, RequestInit])[1].body as string);
    expect(body).toEqual({ sql: "SELECT * FROM ds_stages_sample", datasets: ["ds_stages_sample"], format: "arrow" });
  });

  it("omits datasets for a raw query, and keeps the limit", () => {
    expect(queryBody("SELECT 1", undefined, 50)).toEqual({ sql: "SELECT 1", format: "arrow", limit: 50 });
  });

  it("decodes point queries from the fixture without calling decodeArrow", async () => {
    vi.mocked(decodeArrow).mockClear();
    const bytes = readFileSync(join(__dirname, "..", "..", "..", "..", "testdata", "stages_sample.arrow"));
    const f = vi.fn(
      async () =>
        new Response(bytes, { headers: { "content-type": "application/vnd.apache.arrow.stream" } }),
    );
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    const pd = await c.queryPoints("SELECT * FROM ds_stages_sample", ["ds_stages_sample"], {
      numericColumns: ["registrations"],
    });
    expect(pd.length).toBe(500);
    expect(pd.positions).toBeInstanceOf(Float64Array);
    expect(decodeArrow).not.toHaveBeenCalled();
    const body = JSON.parse((f.mock.calls[0] as unknown as [string, RequestInit])[1].body as string);
    expect(body).toEqual({ sql: "SELECT * FROM ds_stages_sample", datasets: ["ds_stages_sample"], format: "arrow" });
  });

  it("reads a points query for the same SQL once from the cache", async () => {
    const bytes = readFileSync(join(__dirname, "..", "..", "..", "..", "testdata", "stages_sample.arrow"));
    const f = vi.fn(async () => new Response(bytes, { headers: { "content-type": "application/vnd.apache.arrow.stream" } }));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await Promise.all([c.queryPoints("select 1", undefined), c.queryPoints("select  1;", [])]);
    expect(f).toHaveBeenCalledTimes(1);
  });

  it("rejects a point query answered with JSON", async () => {
    const c = createGeoClient({ endpoint: "http://x", fetch: (async () => jsonRes({ rows: 1 })) as never });
    await expect(c.queryPoints("select 1", undefined)).rejects.toMatchObject({ code: "invalid_response" });
  });

  it("passes query_rejected and dataset_forbidden through as server codes", async () => {
    const c = createGeoClient({
      endpoint: "http://x",
      fetch: (async () => jsonRes({ error: { code: "dataset_forbidden", message: "no" } }, 403)) as never,
    });
    await expect(c.queryPoints("SELECT * FROM ds_x", ["ds_x"])).rejects.toMatchObject({ code: "dataset_forbidden" });
  });
});

describe("geo client request paths", () => {
  // IDs that would change the path, the query or the host if they were pasted in raw.
  const hostile = ["../x", "a?b=1", "c#frag", "d&e=f", "g/../../h", "%2e%2e/y"];

  const client = (f: ReturnType<typeof vi.fn>) =>
    createGeoClient({ endpoint: "http://x/", token: "t", fetch: f as never });
  const urlOf = (f: ReturnType<typeof vi.fn>) => new URL((f.mock.calls[0] as unknown as [string])[0]);

  it.each(hostile)("keeps the hostile dataset ID %s in one path segment on the endpoint", async (id) => {
    const f = vi.fn(async () => jsonRes({ id, brief: "", detail: "short" }));
    await client(f).getBrief(id);
    const url = urlOf(f);
    expect(url.origin).toBe("http://x");
    expect(url.pathname).toBe(`/v1/datasets/${encodeURIComponent(id)}/brief`);
    expect([...url.searchParams.keys()]).toEqual(["detail"]);
  });

  it.each(hostile)("keeps the hostile ID %s in one segment for the TileJSON, match and code routes", async (id) => {
    const f = vi.fn(async () => jsonRes({ tiles: [], vector_layers: [] }));
    const c = client(f);
    await c.getTileJson(id);
    expect(urlOf(f).pathname).toBe(`/v1/tiles/${encodeURIComponent(id)}.json`);
    expect(urlOf(f).search).toBe("");

    f.mockClear();
    await c.getMatch(id);
    expect(urlOf(f).origin).toBe("http://x");
    expect(urlOf(f).pathname).toBe(`/v1/geographies/match/${encodeURIComponent(id)}`);

    f.mockClear();
    await c.patchMatch(id, { action: "leave_out", value: "a" } as never);
    expect(urlOf(f).pathname).toBe(`/v1/geographies/match/${encodeURIComponent(id)}`);

    f.mockClear();
    await c.searchCodes(id, "q", 5);
    expect(urlOf(f).pathname).toBe(`/v1/boundaries/${encodeURIComponent(id)}/codes`);
    expect([...urlOf(f).searchParams.keys()].sort()).toEqual(["limit", "q"]);
  });

  it("sends a hostile search term as a single query value", async () => {
    const f = vi.fn(async () => jsonRes({ codes: [] }));
    const q = "a&limit=999#x ?y";
    await client(f).searchCodes("bnd_ke_adm2_2022", q, 5);
    const url = urlOf(f);
    expect(url.searchParams.get("q")).toBe(q);
    expect(url.searchParams.get("limit")).toBe("5");
  });

  it("builds the TileJSON and tile URLs on the configured endpoint only", () => {
    const c = createGeoClient({ endpoint: "http://x/", token: "t", fetch: vi.fn() as never });
    for (const id of hostile) {
      const u = new URL(c.tileJsonUrl(id));
      expect(u.origin).toBe("http://x");
      expect(u.pathname).toBe(`/v1/tiles/${encodeURIComponent(id)}.json`);
      expect(u.search).toBe("");
    }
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

describe("levels: catalog, roll-up and tile-less rows (OUG-32)", () => {
  it("reads the boundary catalog with its zoom, field and title entries", async () => {
    const entry = {
      id: "bnd_ke_adm3_2022",
      brief: "bnd_ke_adm3_2022: 12 wards, code=pcode, parent=bnd_ke_adm2_2022",
      min_zoom: 8,
      max_zoom: 12,
      code_field: "pcode",
      name_field: "ward_name",
      parent: "bnd_ke_adm2_2022",
      vintage: "2022",
      level_title: "Wards",
    };
    const f = vi.fn(async () => jsonRes({ boundaries: [entry] }));
    const c = createGeoClient({ endpoint: "http://x/", fetch: f as never });
    expect(await c.listBoundaries()).toStrictEqual({ boundaries: [entry] });
    expect((f.mock.calls[0] as unknown as [string])[0]).toBe("http://x/v1/boundaries");
  });

  it("posts a roll-up to the coarse boundary and returns the derived dataset", async () => {
    const result = {
      dataset_id: "ds_rolled",
      row_count: 2,
      expires_at: "2030-01-01T00:00:00Z",
      label: "Rolled up",
      method: "parent_sum",
      from: "bnd_ke_adm3_2022",
      to: "bnd_ke_adm2_2022",
    };
    const f = vi.fn(async () => jsonRes(result, 201));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    const body = { dataset: "ds_wards", from: "bnd_ke_adm3_2022", columns: ["pop"] };
    expect(await c.rollup("bnd_ke_adm2_2022", body)).toStrictEqual(result);
    const [url, init] = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("http://x/v1/boundaries/bnd_ke_adm2_2022/rollup");
    expect(init.method).toBe("POST");
    expect(JSON.parse(init.body as string)).toStrictEqual(body);
  });

  it("sends materialize false on a rows request, so an over-limit read is refused and writes nothing", async () => {
    const f = vi.fn(async () => jsonRes({ rows: [{ pcode: "KE047A" }] }));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await c.rows("SELECT pcode FROM ds_a", ["ds_a"], { materialize: false });
    const [, init] = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(JSON.parse(init.body as string)).toMatchObject({ format: "json", materialize: false });
  });

  it("leaves materialize out of the request when the caller does not set it, and keys the cache on it", async () => {
    const f = vi.fn(async () => jsonRes({ rows: [] }));
    const c = createGeoClient({ endpoint: "http://x", fetch: f as never });
    await c.rows("SELECT pcode FROM ds_a", ["ds_a"]);
    const [, init] = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(JSON.parse(init.body as string)).not.toHaveProperty("materialize");
    await c.rows("SELECT pcode FROM ds_a", ["ds_a"], { materialize: false });
    expect(f).toHaveBeenCalledTimes(2);
  });
});
