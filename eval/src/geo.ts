// A small HTTP client for the geo-server routes the evaluation calls. Every /v1 call carries the
// host's bearer token. Nothing here calls a model.

export interface GeoConnection {
  baseUrl: string;
  token: string;
}

export interface ToolResult {
  status: number;
  body: unknown;
}

export class GeoHttpError extends Error {
  constructor(
    readonly status: number,
    readonly body: unknown,
    message: string,
  ) {
    super(message);
  }
}

export function connectionFromEnv(env: NodeJS.ProcessEnv = process.env): GeoConnection {
  const baseUrl = env.GEO_SERVER_URL?.replace(/\/+$/, "");
  const token = env.GEO_SERVER_TOKEN;
  const missing = [
    !baseUrl && "GEO_SERVER_URL",
    !token && "GEO_SERVER_TOKEN",
  ].filter(Boolean);
  if (missing.length > 0) {
    throw new Error(`Missing ${missing.join(", ")}. Set it to the geo-server base URL and the host's bearer token.`);
  }
  return { baseUrl: baseUrl!, token: token! };
}

async function readBody(res: Response): Promise<unknown> {
  const text = await res.text();
  if (text === "") return null;
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

async function send(conn: GeoConnection, method: string, path: string, init: { json?: unknown; form?: FormData } = {}) {
  const headers: Record<string, string> = { Authorization: `Bearer ${conn.token}` };
  let body: BodyInit | undefined;
  if (init.json !== undefined) {
    headers["Content-Type"] = "application/json";
    body = JSON.stringify(init.json);
  } else if (init.form) {
    body = init.form;
  }
  const res = await fetch(`${conn.baseUrl}${path}`, { method, headers, body });
  return { status: res.status, body: await readBody(res) };
}

/** A GET that must answer 2xx. Returns the parsed JSON body (or the text when it is not JSON). */
export async function getOk(conn: GeoConnection, path: string): Promise<unknown> {
  const r = await send(conn, "GET", path);
  if (r.status < 200 || r.status >= 300) {
    throw new GeoHttpError(r.status, r.body, `GET ${path} answered ${r.status}: ${JSON.stringify(r.body)}`);
  }
  return r.body;
}

/** A POST that must answer 2xx. */
export async function postOk(conn: GeoConnection, path: string, init: { json?: unknown; form?: FormData }): Promise<unknown> {
  const r = await send(conn, "POST", path, init);
  if (r.status < 200 || r.status >= 300) {
    throw new GeoHttpError(r.status, r.body, `POST ${path} answered ${r.status}: ${JSON.stringify(r.body)}`);
  }
  return r.body;
}

/**
 * Runs one tool call the way a host forwards it (`POST /v1/llm/tools/{name}`). The status and body
 * are kept whether the call worked or not: a failed call is part of the answer's record.
 */
export async function callTool(conn: GeoConnection, name: string, args: unknown): Promise<ToolResult> {
  return send(conn, "POST", `/v1/llm/tools/${encodeURIComponent(name)}`, { json: args ?? {} });
}

/** The OpenAI-format tool definitions, as geo-server renders them. */
export async function fetchTools(conn: GeoConnection): Promise<unknown[]> {
  return (await getOk(conn, "/v1/llm/tools?format=openai")) as unknown[];
}

/** The prompt fragment for the named components, as geo-server renders it. */
export async function fetchFragment(conn: GeoConnection, components: readonly string[]): Promise<string> {
  const res = await fetch(
    `${conn.baseUrl}/v1/llm/prompt?components=${encodeURIComponent(components.join(","))}`,
    { headers: { Authorization: `Bearer ${conn.token}` } },
  );
  if (!res.ok) throw new Error(`GET /v1/llm/prompt answered ${res.status}: ${await res.text()}`);
  return res.text();
}

export interface DatasetRecord {
  id: string;
  name: string;
  kind: string;
}

/** Every dataset the token's host can see, with its name (the `name` of the full record). */
export async function listDatasets(conn: GeoConnection): Promise<DatasetRecord[]> {
  const body = (await getOk(conn, "/v1/datasets")) as { datasets: DatasetRecord[] };
  return body.datasets;
}

export async function fetchBrief(conn: GeoConnection, id: string): Promise<unknown> {
  return getOk(conn, `/v1/datasets/${encodeURIComponent(id)}/brief`);
}
