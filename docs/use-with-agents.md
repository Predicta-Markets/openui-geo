# Use with agents

geo-server gives an agent two things: a **prompt fragment** that teaches it the map components, and **tools**
that let it find datasets and query them. It serves the tools in the OpenAI, Anthropic and MCP formats, so
the same server works with Claude, with any OpenAI-compatible endpoint (vLLM in production), and with
MCP clients such as Claude Code.

The agent never gets geometry or raw rows. `run_sql` returns at most 20 rows and leaves geometry out, and larger
results are saved as a dataset that the agent names by ID. See [LLM surface](llm-surface.md) for the rules.

The agent's job is to write OpenUI Lang. Your app renders it with the components
([Use with OpenUI](use-with-openui.md)).

## What the agent gets

| Piece | Where it comes from |
| --- | --- |
| Prompt fragment | `getGeoPrompt(endpoint, components)`, or `GET /v1/llm/prompt` |
| Tools | `getGeoTools(endpoint, format)`, or `GET /v1/llm/tools?format=openai\|anthropic\|mcp` |
| Running a tool | `POST /v1/llm/tools/{name}` with the tool's arguments as JSON |

The main tools are `list_datasets`, `describe_dataset`, `run_sql`, `raster_stats` and `spatial_join`. Every call
carries the host's bearer token, and the host is taken from the token, so an agent sees only the datasets its
host owns or was granted.

## Claude (Anthropic API)

Ask for the tools in the `anthropic` format, send the prompt fragment as part of the system prompt, and run each
`tool_use` block on geo-server:

```ts
import Anthropic from "@anthropic-ai/sdk";
import { getGeoPrompt, getGeoTools } from "@levdex/openui-geo/core";

const geo = { endpoint: "https://geo.example.com", token: process.env.GEO_TOKEN! };
const opts = { token: geo.token };
const system = [
  yourSystemPrompt,
  await getGeoPrompt(geo.endpoint, ["GeoMap", "VectorLayer", "MapLegend"], opts),
].join("\n\n");
const tools = await getGeoTools(geo.endpoint, "anthropic", opts);

const anthropic = new Anthropic();

export async function answerWithMap(question: string): Promise<string> {
  const messages: Anthropic.MessageParam[] = [{ role: "user", content: question }];

  for (let step = 0; step < 6; step++) {
    const reply = await anthropic.messages.create({
      model: "claude-sonnet-5-6",
      max_tokens: 2048,
      system,
      tools,
      messages,
    });
    messages.push({ role: "assistant", content: reply.content });
    const calls = reply.content.filter((b): b is Anthropic.ToolUseBlock => b.type === "tool_use");
    if (calls.length === 0) {
      // The text is OpenUI Lang. Hand it to <Renderer>.
      return reply.content.flatMap((b) => (b.type === "text" ? [b.text] : [])).join("");
    }
    const results = await Promise.all(
      calls.map(async (call) => {
        const res = await fetch(`${geo.endpoint}/v1/llm/tools/${call.name}`, {
          method: "POST",
          headers: { Authorization: `Bearer ${geo.token}`, "Content-Type": "application/json" },
          body: JSON.stringify(call.input),
        });
        // A failed call goes back to the model as an error, so it can fix its query.
        return { type: "tool_result" as const, tool_use_id: call.id, content: await res.text(), is_error: !res.ok };
      }),
    );
    messages.push({ role: "user", content: results });
  }
  throw new Error("No answer within 6 steps.");
}
```

Cache the system prompt: the fragment is the same text for the same components, so it is a good prompt prefix.

## OpenAI-compatible endpoints and vLLM

This loop uses plain `fetch` and no LLM SDK. It sends the prompt and the tools, runs each tool call on geo-server, and
returns the model's final text, which is OpenUI Lang. Run it on your backend, because it holds the model endpoint and the token:

<!-- snippet: examples/host-app/src/integration/tool-loop.ts -->
```ts
// From docs/use-with-agents.md: the host's model loop against an OpenAI-compatible endpoint
// (vLLM in production). Plain fetch and hand-written types, so no LLM SDK is added. Typechecked by
// `checks.sh ts` (examples/host-app); the tests never call a model.
import { getGeoPrompt, getGeoTools, type OpenAiTool } from "@levdex/openui-geo/core";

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
```
<!-- /snippet -->

Send the returned text to the browser and render it there, as in [Use with OpenUI](use-with-openui.md#4-render-the-answer).

## MCP clients (Claude Code and others)

geo-server serves the same tools, the prompt and dataset briefs over MCP at `/mcp` (Streamable HTTP). An MCP
client needs no glue code. With Claude Code:

```sh
claude mcp add --transport http geo https://geo.example.com/mcp \
  --header "Authorization: Bearer <token>"
```

Or in a project's `.mcp.json`:

```json
{
  "mcpServers": {
    "geo": {
      "type": "http",
      "url": "https://geo.example.com/mcp",
      "headers": { "Authorization": "Bearer <token>" }
    }
  }
}
```

- The server checks the `Host` header. Set `GEO_PUBLIC_URL` to the address clients use, or only
  loopback names are accepted.
- `tools/list` gives the tools. `prompts/get` with the prompt `geo_map_prompt` returns the prompt fragment for
  the components you name. `resources/list` gives each dataset's brief as `geo://datasets/{id}/brief`.
- An MCP agent can explore datasets and run queries, but it has no map to draw on. The map is drawn by your app from the OpenUI
  Lang the agent writes. Use an MCP agent to explore and answer, and the in-app loop above to show maps.

[LLM surface](llm-surface.md#mcp-endpoint) lists the MCP errors and limits.

## Check the agent

`eval/` in the repository asks a model 22 geographic questions and checks the Lang it writes. It replays
recorded answers in CI with no model. Run it against your own endpoint to see how your model does with the prompt.
See [Versioning](versioning.md) for keeping the package, the prompt and geo-server in step.
