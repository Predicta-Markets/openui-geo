// Helpers for a host's LLM: the prompt fragment and the tool definitions from geo-server.
// Plain fetch, no OpenUI imports (see the architecture test).
import type { ApiErrorBody } from "./api-types";
import { GeoError } from "./errors";

/** The wire formats geo-server renders tool definitions in. */
export type ToolFormat = "openai" | "anthropic" | "mcp";

export interface LlmOptions {
  /** The host's bearer token. Every `/v1/*` route needs one. */
  token?: string;
  /** Overrides `globalThis.fetch`, for tests and hosts with their own transport. */
  fetch?: typeof fetch;
}

/** An OpenAI-style function tool, as `getGeoTools(…, "openai")` returns it. */
export interface OpenAiTool {
  type: "function";
  function: { name: string; description: string; parameters: Record<string, unknown> };
}

/** An Anthropic tool definition. */
export interface AnthropicTool {
  name: string;
  description: string;
  input_schema: Record<string, unknown>;
}

/** An MCP tool definition. */
export interface McpTool {
  name: string;
  description: string;
  inputSchema: Record<string, unknown>;
}

function baseUrl(endpoint: string): string {
  return endpoint.replace(/\/+$/, "");
}

async function getJson(url: string, opts: LlmOptions): Promise<{ res: Response; body: unknown }> {
  const doFetch = opts.fetch ?? globalThis.fetch;
  const headers: Record<string, string> = { Accept: "application/json, text/plain" };
  if (opts.token) headers.Authorization = `Bearer ${opts.token}`;
  let res: Response;
  try {
    res = await doFetch(url, { headers });
  } catch (e) {
    if ((e as Error)?.name === "AbortError") throw e;
    throw new GeoError("network", `Could not reach geo-server: ${(e as Error)?.message ?? "request failed"}`);
  }
  if (!res.ok) throw await toLlmError(res);
  const isText = (res.headers.get("content-type") ?? "").startsWith("text/plain");
  return { res, body: isText ? await res.text() : await res.json() };
}

async function toLlmError(res: Response): Promise<GeoError> {
  let body: Partial<ApiErrorBody> | undefined;
  try {
    body = (await res.json()) as Partial<ApiErrorBody>;
  } catch {
    /* not JSON */
  }
  const e = body?.error;
  if (e && typeof e.code === "string") return new GeoError(e.code, String(e.message ?? res.statusText), res.status);
  const code = res.status === 401 || res.status === 403 ? "unauthorized" : "invalid_response";
  return new GeoError(code, `geo-server answered ${res.status} ${res.statusText}`.trim(), res.status);
}

/**
 * The prompt fragment for the named components, as text for a system prompt. The same names
 * always give the same text, so a host can cache it as a prompt prefix.
 */
export async function getGeoPrompt(
  endpoint: string,
  components: readonly string[],
  opts: LlmOptions = {},
): Promise<string> {
  const query = encodeURIComponent(components.join(","));
  const { body } = await getJson(`${baseUrl(endpoint)}/v1/llm/prompt?components=${query}`, opts);
  if (typeof body !== "string") throw new GeoError("invalid_response", "geo-server did not return a prompt fragment.");
  return body;
}

/** The tool definitions in one wire format, sorted by name. */
export async function getGeoTools(
  endpoint: string,
  format: "openai",
  opts?: LlmOptions,
): Promise<OpenAiTool[]>;
export async function getGeoTools(endpoint: string, format: "anthropic", opts?: LlmOptions): Promise<AnthropicTool[]>;
export async function getGeoTools(endpoint: string, format: "mcp", opts?: LlmOptions): Promise<McpTool[]>;
export async function getGeoTools(
  endpoint: string,
  format: ToolFormat = "openai",
  opts: LlmOptions = {},
): Promise<OpenAiTool[] | AnthropicTool[] | McpTool[]> {
  const { body } = await getJson(`${baseUrl(endpoint)}/v1/llm/tools?format=${format}`, opts);
  if (!Array.isArray(body)) throw new GeoError("invalid_response", "geo-server did not return a tool list.");
  return body as OpenAiTool[] | AnthropicTool[] | McpTool[];
}
