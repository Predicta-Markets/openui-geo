// Step 4 of docs/integration.md: the host's model loop against an OpenAI-compatible endpoint
// (vLLM in production). Plain fetch and hand-written types, so no LLM SDK is added. Typechecked by
// `checks.sh ts` (examples/host-app); the tests never call a model.
import { getGeoPrompt, getGeoTools, type OpenAiTool } from "@predicta-markets/openui-geo/core";

export interface ToolCall {
  id: string;
  type: "function";
  function: { name: string; arguments: string };
}

export interface ChatMessage {
  role: "system" | "user" | "assistant" | "tool";
  content: string | null;
  tool_calls?: ToolCall[];
  tool_call_id?: string;
}

interface ChatCompletion {
  choices: { message: ChatMessage; finish_reason: string | null }[];
}

export interface AnswerOptions {
  /** The OpenAI-compatible base URL, for example http://vllm:8000/v1. */
  llmBaseUrl: string;
  model: string;
  /** The host's own system prompt. The geo prompt fragment is added after it. */
  systemPrompt: string;
  /** geo-server's base URL and the host's bearer token. */
  geo: { endpoint: string; token: string };
  /** The components this answer may use, for example ["GeoMap", "VectorLayer", "MapLegend"]. */
  components: string[];
  question: string;
  /** Model calls allowed before the loop gives up. Default 6. */
  maxSteps?: number;
  fetch?: typeof fetch;
}

/** Answers one question with a map. Returns the model's final text, which is OpenUI Lang. */
export async function answerWithMap(opts: AnswerOptions): Promise<string> {
  const doFetch = opts.fetch ?? globalThis.fetch;
  const { endpoint, token } = opts.geo;
  const prompt = await getGeoPrompt(endpoint, opts.components, { token, fetch: doFetch });
  const tools: OpenAiTool[] = await getGeoTools(endpoint, "openai", { token, fetch: doFetch });

  const messages: ChatMessage[] = [
    { role: "system", content: `${opts.systemPrompt}\n\n${prompt}` },
    { role: "user", content: opts.question },
  ];

  for (let step = 0; step < (opts.maxSteps ?? 6); step += 1) {
    const message = await complete(opts, messages, tools, doFetch);
    messages.push(message);
    if (!message.tool_calls || message.tool_calls.length === 0) return message.content ?? "";
    for (const call of message.tool_calls) {
      const result = await runTool(call, opts.geo, doFetch);
      messages.push({ role: "tool", tool_call_id: call.id, content: result });
    }
  }
  throw new Error("The model did not finish the answer within the step limit.");
}

async function complete(
  opts: AnswerOptions,
  messages: ChatMessage[],
  tools: OpenAiTool[],
  doFetch: typeof fetch,
): Promise<ChatMessage> {
  const res = await doFetch(`${opts.llmBaseUrl.replace(/\/+$/, "")}/chat/completions`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ model: opts.model, messages, tools, tool_choice: "auto" }),
  });
  if (!res.ok) throw new Error(`The model endpoint answered ${res.status}.`);
  const body = (await res.json()) as ChatCompletion;
  const message = body.choices[0]?.message;
  if (!message) throw new Error("The model endpoint returned no message.");
  return message;
}

/**
 * Runs one tool call on geo-server with the host's token. The body is the tool's arguments as
 * the model wrote them. The text goes back to the model as the tool result, errors included:
 * geo-server's error message says what to fix.
 */
async function runTool(
  call: ToolCall,
  geo: { endpoint: string; token: string },
  doFetch: typeof fetch,
): Promise<string> {
  const url = `${geo.endpoint.replace(/\/+$/, "")}/v1/llm/tools/${encodeURIComponent(call.function.name)}`;
  const res = await doFetch(url, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${geo.token}` },
    body: call.function.arguments || "{}",
  });
  return res.text();
}
