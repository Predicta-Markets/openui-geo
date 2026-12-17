import type {
  ApiErrorBody,
  BriefDetail,
  DatasetBrief,
  DatasetRecord,
  QueryOptions,
  QueryResult,
  Row,
  RowsOptions,
} from "./api-types";
import { decodeArrow } from "./arrow";
import { RequestCache } from "./cache";
import { GeoError } from "./errors";
import { DATASET_ID, queryKey } from "./sql";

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
  tileJsonUrl(id: string): string;
  clearCache(): void;
}

const ARROW = "application/vnd.apache.arrow.stream";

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
          await request(`/v1/datasets/${encodeURIComponent(id)}/brief?detail=${detail}`),
        ),
      ),
    query: (sql, datasets, o = {}) =>
      cache.get("query", `${queryKey(sql, datasets)}\n${o.limit ?? ""}`, async () => {
        const res = await request(
          "/v1/query",
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ sql, datasets, ...(o.limit ? { limit: o.limit } : {}) }),
            signal: o.signal,
          },
          `${ARROW}, application/json;q=0.9`,
        );
        if ((res.headers.get("content-type") ?? "").includes(ARROW)) {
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
      return cache.get("rows", `${queryKey(sql, datasets)}\nformat=json\n${o.limit ?? ""}`, async () => {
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
            }),
            signal: o.signal,
          },
          "application/json",
        );
        return rowsFromBody(await json<unknown>(res));
      });
    },
    tileJsonUrl: (id) => `${endpoint}/v1/tiles/${encodeURIComponent(id)}.json`,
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
