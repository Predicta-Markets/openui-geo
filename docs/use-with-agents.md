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

Use `getGeoTools(endpoint, "openai")` and the same loop shape. Step 4 of the
[integration guide](integration.md#step-4-give-the-model-the-prompt-fragment-and-the-tools) has a complete,
typechecked loop that uses plain `fetch` and no LLM SDK.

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
