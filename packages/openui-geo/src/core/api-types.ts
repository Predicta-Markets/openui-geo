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
  /**
   * Sent as `materialize` on the query. `false` answers `row_limit` instead of writing a derived
   * dataset when the result is over the limit (VectorLayer levels read rows this way).
   */
  materialize?: boolean;
}

/** One boundary of the catalog, as `GET /v1/boundaries` lists it (OUG-32 fields included). */
export interface BoundaryEntry {
  id: string;
  brief: string;
  min_zoom: number;
  max_zoom: number;
  code_field: string;
  name_field: string | null;
  parent: string | null;
  vintage: string;
  /** The plural display title of the level, such as "Wards". */
  level_title: string;
}

export interface BoundaryList {
  boundaries: BoundaryEntry[];
}

/** Request body for `POST /v1/boundaries/{id}/rollup`: counts summed from `from` up to `{id}`. */
export interface RollupRequest {
  dataset: string;
  from: string;
  columns: string[];
}

/** The rolled-up dataset. Its values are exact sums, labelled "Rolled up", never estimates. */
export interface RollupResult {
  dataset_id: string;
  row_count: number;
  expires_at: string;
  label: string;
  method: string;
  from: string;
  to: string;
}

/** Status of one distinct value in a geography join (geo-server `status.rs`). */
export type MatchStatus = "auto" | "suggested" | "accepted" | "chosen" | "left_out" | "unmatched";

export interface MatchCandidate {
  code: string;
  name: string | null;
  score: number;
}

/** One distinct value of the source column. `value` is "" for a blank value. */
export interface MatchRow {
  value: string;
  row_count: number;
  status: MatchStatus;
  code: string | null;
  name: string | null;
  confidence: number | null;
  candidates: MatchCandidate[];
}

/** A geography join: header counts, the target, and every row. */
export interface MatchView {
  join: string;
  source: string;
  column: string;
  target: string;
  level: string;
  vintage: string;
  unmatched_rows: number;
  total_rows: number;
  accept_all_threshold: number;
  rows: MatchRow[];
}

/** One decision on a join (`PATCH /v1/geographies/match/{join}`). */
export type MatchAction =
  | { action: "accept"; value: string }
  | { action: "accept_all_above"; threshold: number }
  | { action: "choose"; value: string; code: string }
  | { action: "leave_out"; value: string };

export interface CodeItem {
  code: string;
  name: string | null;
  parent_code: string | null;
}

export interface CodeList {
  codes: CodeItem[];
}

/** `GET /v1/version`. `contract_version` is the major.minor the server's prompt and tools embed. */
export interface VersionInfo {
  version: string;
  git_sha: string;
  contract_version: string;
}
