// Hand-written geo-server v1 types. Replace with `openapi-typescript` output once
// geo-server publishes an OpenAPI file (OUG-4 follow-up).

export type BriefDetail = "short" | "full";

export interface DatasetRecord {
  id: string;
  name: string;
  kind: string;
  [key: string]: unknown;
}

export interface DatasetBrief {
  id: string;
  detail: BriefDetail;
  [key: string]: unknown;
}

/** Request body for /v1/query. Built by query-contract.ts; see OUG-9 for the server side. */
export interface QueryRequest {
  sql: string;
  datasets?: string[];
  format: "arrow";
  limit?: number;
}

export interface ApiErrorBody {
  error: { code: string; message: string };
}

/** Column arrays, no row objects. */
export interface ColumnarResult {
  columns: Record<string, ArrayLike<unknown>>;
  numRows: number;
}

/** A query returns Arrow columns, or JSON when the server answers with JSON. */
export type QueryResult = ColumnarResult | { json: unknown };

export interface QueryOptions {
  limit?: number;
  signal?: AbortSignal;
}

/** One row of a JSON query result. Geometry arrives as WKB hex. */
export type Row = Record<string, unknown>;

export interface RowsOptions {
  limit?: number;
  signal?: AbortSignal;
}
