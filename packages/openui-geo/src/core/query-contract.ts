// The only file that knows the shape of geo-server's POST /v1/query (OUG-9). Body fields, the
// dataset-to-table mapping and the error codes live here. If OUG-9 differs from the plan, change
// this file and the `format` line in client.ts; nothing else should need to move.
import { GeoError } from "./errors";

/** Response media type for an Arrow IPC stream. */
export const ARROW_MIME = "application/vnd.apache.arrow.stream";

/** Arrow field metadata key that marks the geometry column (GeoArrow WKB). */
export const EXTENSION_KEY = "ARROW:extension:name";
export const GEOARROW_WKB = "geoarrow.wkb";

/** Error codes geo-server answers /v1/query with. Other codes still pass through unchanged. */
export const QUERY_ERROR_CODES = [
  "query_rejected",
  "dataset_not_found",
  "dataset_forbidden",
  "query_timeout",
  "row_limit",
] as const;

/** A dataset ID is also its table name: `ds_` then lowercase letters, digits and underscores. */
const DATASET_ID = /^ds_[a-z0-9_]+$/;

export interface QueryBody {
  sql: string;
  /**
   * Dataset IDs the query reads. A `dataset` prop sends `[id]`, so the server can answer
   * `dataset_forbidden`. A raw `query` omits the field; the server resolves `ds_…` names from the SQL.
   */
  datasets?: string[];
  format: "arrow";
  limit?: number;
}

/** SQL that reads one dataset. The table name is the dataset ID itself (OUG-9 naming). */
export function datasetSql(id: string): string {
  if (!DATASET_ID.test(id)) {
    throw new GeoError("query_rejected", `"${id}" is not a dataset ID. Dataset IDs look like ds_stages_sample.`);
  }
  return `SELECT * FROM ${id}`;
}

/** The request body for /v1/query. Empty or missing `datasets` is left out of the body. */
export function queryBody(sql: string, datasets: readonly string[] | undefined, limit?: number): QueryBody {
  const body: QueryBody = { sql, format: "arrow" };
  if (datasets && datasets.length > 0) body.datasets = [...datasets];
  if (limit) body.limit = limit;
  return body;
}
