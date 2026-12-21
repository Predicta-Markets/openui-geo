import type {
  ApiErrorBody,
  BriefDetail,
  CodeList,
  DatasetBrief,
  BoundaryList,
  DatasetRecord,
  MatchAction,
  MatchView,
  QueryOptions,
  QueryResult,
  Row,
  RollupRequest,
  RollupResult,
  RowsOptions,
  VersionInfo,
} from "./api-types";
import { decodeArrow, decodePoints, type PointData } from "./arrow";
import { RequestCache } from "./cache";
import { GeoError } from "./errors";
import { ARROW_MIME, queryBody } from "./query-contract";
import { DATASET_ID, queryKey } from "./sql";
import { tileJsonQuery, type RasterTileJsonParams, type TileJson } from "./tilejson";

export interface GeoClientOptions {
  endpoint: string;
  token?: string;
  getToken?: () => string | null | undefined | Promise<string | null | undefined>;
  fetch?: typeof fetch;
  cache?: RequestCache;
}

export interface GeoClient {
  readonly endpoint: string;
  getDataset(id: string): Promise<DatasetRecord>;
  getBrief(id: string, detail?: BriefDetail): Promise<DatasetBrief>;
  query(sql: string, datasets: string[], opts?: QueryOptions): Promise<QueryResult>;
  /** Read rows as JSON objects (`format: "json"`). The only place that knows the OUG-9 rows shape. */
  rows(sql: string, datasets: string[], opts?: RowsOptions): Promise<Row[]>;
  /**
   * The TileJSON for a vector or raster dataset. Its `tiles` are passed to MapLibre unchanged.
   * Raster params (colormap, rescale, expression) go in the URL and in the cache key, so two
   * layers on one COG with different params never share tiles.
   */
  getTileJson(id: string, params?: RasterTileJsonParams): Promise<TileJson>;
  /** A point query: decodes WKB points and numeric columns straight from Arrow buffers. */
  queryPoints(sql: string, datasets: string[] | undefined, opts?: PointQueryOptions): Promise<PointData>;
  tileJsonUrl(id: string): string;
  /** A geography join: its header counts and every row. Read by the owner or a granted host. */
  getMatch(joinId: string): Promise<MatchView>;
  /** One decision on a join. Only the owner may change it; the source data is not touched. */
  patchMatch(joinId: string, action: MatchAction): Promise<MatchView>;
  /** The server's version and the contract version it embeds (`GET /v1/version`). */
  getVersion(): Promise<VersionInfo>;
  /** The boundary catalog this key can see, with zoom windows, code and name fields and parents. */
  listBoundaries(): Promise<BoundaryList>;
  /**
   * Sums a dataset's counts from a finer boundary up to `boundaryId` by parent links (OUG-32). The
   * result is a new derived dataset; it is not cached, so the caller keys the call on its inputs.
   */
  rollup(boundaryId: string, body: RollupRequest): Promise<RollupResult>;
  /** Codes of a boundary whose code or name contains `q`, for the picker. */
  searchCodes(boundaryId: string, q: string, limit?: number): Promise<CodeList>;
  clearCache(): void;
}

export function createGeoClient(opts: GeoClientOptions): GeoClient {
  const endpoint = opts.endpoint.replace(/\/+$/, "");
  const cache = opts.cache ?? new RequestCache(endpoint);
  const doFetch = (input: string, init: RequestInit) => (opts.fetch ?? globalThis.fetch)(input, init);

  async function request(path: string, init: RequestInit = {}, accept = "application/json"): Promise<Response> {
    const headers: Record<string, string> = { Accept: accept, ...(init.headers as Record<string, string>) };
    const token = opts.getToken ? await opts.getToken() : opts.token;
    if (token) headers.Authorization = `Bearer ${token}`;
    let res: Response;
    try {
      res = await doFetch(endpoint + path, { ...init, headers });
    } catch (e) {
      if ((e as Error)?.name === "AbortError") throw e;
      throw new GeoError("network", `Could not reach geo-server: ${(e as Error)?.message ?? "request failed"}`);
    }
    if (!res.ok) throw await toError(res);
    return res;
  }

  function postQuery(sql: string, datasets: string[] | undefined, o: QueryOptions, accept: string): Promise<Response> {
    return request(
      "/v1/query",
      {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(queryBody(sql, datasets, o.limit)),
        signal: o.signal,
      },
      accept,
    );
  }

  async function json<T>(res: Response): Promise<T> {
    try {
      return (await res.json()) as T;
    } catch {
      throw new GeoError("invalid_response", "geo-server returned a response that is not valid JSON", res.status);
    }
  }

  return {
    endpoint,
    getDataset: (id) =>
      cache.get("dataset", id, async () =>
        json<DatasetRecord>(await request(`/v1/datasets/${encodeURIComponent(id)}`)),
      ),
    getBrief: (id, detail = "short") =>
      cache.get("brief", `${id}\n${detail}`, async () =>
        json<DatasetBrief>(
          await request(`/v1/datasets/${encodeURIComponent(id)}/brief?${new URLSearchParams({ detail })}`),
        ),
      ),
    query: (sql, datasets, o = {}) =>
      cache.get("query", `${queryKey(sql, datasets)}\n${o.limit ?? ""}`, async () => {
        const res = await postQuery(sql, datasets, o, `${ARROW_MIME}, application/json;q=0.9`);
        if ((res.headers.get("content-type") ?? "").includes(ARROW_MIME)) {
          return decodeArrow(await res.arrayBuffer());
        }
        return { json: await json<unknown>(res) };
      }),
    rows: (sql, datasets, o = {}) => {
      for (const d of datasets) {
        if (!DATASET_ID.test(d)) {
          return Promise.reject(new GeoError("query_rejected", `"${d}" is not a dataset ID`));
        }
      }
      const materialize = o.materialize === undefined ? "" : `\nmaterialize=${o.materialize}`;
      return cache.get("rows", `${queryKey(sql, datasets)}\nformat=json\n${o.limit ?? ""}${materialize}`, async () => {
        const res = await request(
          "/v1/query",
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({
              sql,
              datasets,
              format: "json",
              ...(o.limit ? { limit: o.limit } : {}),
              ...(o.materialize === undefined ? {} : { materialize: o.materialize }),
            }),
            signal: o.signal,
          },
          "application/json",
        );
        return rowsFromBody(await json<unknown>(res));
      });
    },
    getTileJson: (id, params) => {
      const query = tileJsonQuery(params);
      // No params: the key and the URL are the bare dataset path, as before.
      const key = query ? `${id}\n${query}` : id;
      const path = `/v1/tiles/${encodeURIComponent(id)}.json${query ? `?${query}` : ""}`;
      return cache.get("tilejson", key, async () => json<TileJson>(await request(path)));
    },
    queryPoints: (sql, datasets, o = {}) => {
      const numericColumns = [...new Set(o.numericColumns ?? [])].sort();
      // The key covers what was decoded, so a different column set never reuses the buffers.
      const key = [queryKey(sql, datasets ?? []), o.limit ?? "", o.geometryColumn ?? "", numericColumns.join(",")].join("\n");
      return cache.get("points", key, async () => {
        const res = await postQuery(sql, datasets, o, ARROW_MIME);
        if (!(res.headers.get("content-type") ?? "").includes(ARROW_MIME)) {
          throw new GeoError("invalid_response", "geo-server answered a point query with something other than Arrow");
        }
        return decodePoints(await res.arrayBuffer(), { geometryColumn: o.geometryColumn, numericColumns });
      });
    },
    tileJsonUrl: (id) => `${endpoint}/v1/tiles/${encodeURIComponent(id)}.json`,
    getMatch: async (joinId) =>
      json<MatchView>(await request(`/v1/geographies/match/${encodeURIComponent(joinId)}`)),
    patchMatch: async (joinId, action) =>
      json<MatchView>(
        await request(`/v1/geographies/match/${encodeURIComponent(joinId)}`, {
          method: "PATCH",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(action),
        }),
      ),
    listBoundaries: async () => json<BoundaryList>(await request("/v1/boundaries")),
    rollup: async (boundaryId, body) =>
      json<RollupResult>(
        await request(`/v1/boundaries/${encodeURIComponent(boundaryId)}/rollup`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body),
        }),
      ),
    searchCodes: async (boundaryId, q, limit = 20) => {
      const params = new URLSearchParams({ limit: String(limit) });
      if (q.trim()) params.set("q", q.trim());
      return json<CodeList>(
        await request(`/v1/boundaries/${encodeURIComponent(boundaryId)}/codes?${params}`),
      );
    },
    getVersion: async () => json<VersionInfo>(await request("/v1/version")),
    clearCache: () => cache.clear(),
  };
}

/** Accepts a bare array of row objects or `{ rows: [...] }`. Anything else is an invalid response. */
function rowsFromBody(body: unknown): Row[] {
  const rows = Array.isArray(body) ? body : (body as { rows?: unknown } | null)?.rows;
  const ok =
    Array.isArray(rows) && rows.every((r) => r !== null && typeof r === "object" && !Array.isArray(r));
  if (!ok) throw new GeoError("invalid_response", "geo-server returned rows in an unexpected shape");
  return rows as Row[];
}

export interface PointQueryOptions extends QueryOptions {
  /** Geometry column; defaults to the field marked `geoarrow.wkb`. */
  geometryColumn?: string;
  /** Columns read as numbers. A column of another type stays in the Arrow table. */
  numericColumns?: string[];
}

async function toError(res: Response): Promise<GeoError> {
  let body: Partial<ApiErrorBody> | undefined;
  try {
    body = (await res.json()) as Partial<ApiErrorBody>;
  } catch {
    /* not JSON */
  }
  const e = body?.error;
  if (e && typeof e.code === "string") {
    return new GeoError(e.code, String(e.message ?? res.statusText), res.status);
  }
  const code = res.status === 401 || res.status === 403 ? "unauthorized" : "invalid_response";
  return new GeoError(code, `geo-server answered ${res.status} ${res.statusText}`.trim(), res.status);
}
