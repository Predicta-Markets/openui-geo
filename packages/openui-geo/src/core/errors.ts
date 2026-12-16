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
