/** Typed error for every geo-server failure. `code` is a server code or one of
 * `network`, `invalid_response`, `unauthorized`. */
export class GeoError extends Error {
  readonly code: string;
  readonly status?: number;

  constructor(code: string, message: string, status?: number) {
    super(message);
    this.name = "GeoError";
    this.code = code;
    this.status = status;
  }
}

/** Plain-words text for the query error codes from `POST /v1/query`. */
export const QUERY_ERROR_MESSAGES: Readonly<Record<string, string>> = {
  query_rejected: "This query is not allowed. Only read-only SELECT queries on listed datasets run.",
  dataset_not_found: "A dataset in this table does not exist.",
  dataset_forbidden: "This workspace cannot read a dataset in this table.",
  query_timeout: "The query took too long and was stopped.",
  row_limit: "The query returned more rows than the limit allows. Filter it or lower the limit.",
};

/** Readable text for a failure: the mapped query message when there is one, else the server's message. */
export function readableError(e: { code: string; message: string }): string {
  return QUERY_ERROR_MESSAGES[e.code] ?? e.message;
}
