# Integrate openui-geo in five steps

This guide takes a host from nothing to a map that its model composes. You run geo-server, install the
package and merge its components into your OpenUI library, register the files the map draws, give the
model the prompt fragment and the tools, and render the answer. The code in steps 2 and 4 is the code
in `examples/host-app/src/integration/`, and `checks.sh ts` typechecks it, so the samples here compile.

Each step links to the reference for its details: [server settings](../server/README.md), [components](components.md),
[API reference](api.md), [LLM surface](llm-surface.md), [storage](storage.md), [geographies](geographies.md)
and [projections](projection-contract.md).

## Before you start

- Node.js 26 and pnpm (the versions CI uses).
- Docker, or a Rust toolchain (`server/rust-toolchain.toml`) to run geo-server from source.
- PostgreSQL with PostGIS. geo-server creates the `postgis` extension on its first `migrate`, so the
  database role needs the right to create extensions.
- An OpenAI-compatible model endpoint for step 4. vLLM is what production uses; any compatible
  endpoint works.

## Step 1: Run geo-server

Run the published image, `ghcr.io/predicta-markets/geo-server:0.4.4` (a public image on GitHub's container registry, so no login is needed;
the tag is the release version). The image sets the bind address and the DuckDB spatial extension. `GEO_SERVER_TOKEN` takes one entry per host, `host=token`, and `GEO_TILE_SIGNING_SECRET`
signs tile URLs, so use a random value of your own:

```sh
docker pull ghcr.io/predicta-markets/geo-server:0.4.4
docker run --rm -p 127.0.0.1:8080:8080 \
  -v geo-server-data:/var/lib/geo-server \
  -e GEO_SERVER_TOKEN=levdex=<token> \
  -e GEO_DATABASE_URL=postgres://<user>:<password>@<host>:5432/<db> \
  -e GEO_TILE_SIGNING_SECRET=<random-secret> \
  -e GEO_PUBLIC_URL=http://127.0.0.1:8080 \
  ghcr.io/predicta-markets/geo-server:0.4.4
```

To build the image from a checkout instead, run `docker build -f server/Dockerfile -t geo-server .` from the repository root
and use `geo-server` as the image name.

From source, the same settings are environment variables, and `GEO_DUCKDB_EXTENSION_DIR` must point at a
folder with the DuckDB spatial extension:

```sh
cargo run --manifest-path server/Cargo.toml -- migrate
cargo run --manifest-path server/Cargo.toml -- serve
```

Check that it answers. `/health` needs no token; `/v1/version` needs the host's token:

```sh
curl -s http://127.0.0.1:8080/health
curl -s -H "Authorization: Bearer <token>" http://127.0.0.1:8080/v1/version
```

Every setting, its default and the limits are in [`server/README.md`](../server/README.md#settings).

## Step 2: Install the package and merge `geoComponents`

Install the package with React 18 and the pinned OpenUI runtime. `@openuidev/react-lang` must be 1.3.0
exactly, because the components are written against it:

```sh
pnpm add @levdex/openui-geo @openuidev/react-lang@1.3.0 zod@^4
```

> The package is published on npm as `@levdex/openui-geo` (0.2.0 at the time of writing). To try
> unreleased changes, build it from this repository (`pnpm -C packages/openui-geo build`) and add it by path.

The package has three entries. `@levdex/openui-geo/core` holds the map, the layers, the controls
and the geo-server client. `@levdex/openui-geo/openui` holds the OpenUI registrations, and its
`geoComponents` list has every geo component. Merge that list into your library, make `GeoMap` the root,
and wrap the answer in `GeoProvider` so the components can reach geo-server:

<!-- snippet: examples/host-app/src/integration/react-setup.tsx -->
```tsx
// Step 2 of docs/integration.md: merge the geo components into the host's OpenUI library, and
// render the model's answer inside a GeoProvider. Typechecked by `checks.sh ts` (examples/host-app).
import { Renderer, createLibrary } from "@openuidev/react-lang";
import { GeoProvider } from "@levdex/openui-geo/core";
import { geoComponents } from "@levdex/openui-geo/openui";

// The host's own components go in `components` next to the geo ones. GeoMap is the root,
// so the model's answer starts with `root = GeoMap(...)`.
export const library = createLibrary({
  components: [...geoComponents],
  root: "GeoMap",
});

export interface MapAnswerProps {
  /** geo-server's base URL, for example https://geo.example.com. */
  endpoint: string;
  /** The host's bearer token for geo-server. */
  token: string;
  /** The OpenUI Lang the model wrote. */
  response: string;
}

export function MapAnswer({ endpoint, token, response }: MapAnswerProps) {
  return (
    <GeoProvider endpoint={endpoint} token={token}>
      <Renderer response={response} library={library} />
    </GeoProvider>
  );
}
```
<!-- /snippet -->

`GeoProvider` takes your geo-server endpoint and token. The components fetch tiles and data from geo-server
themselves, so the browser needs the token. If the token must stay on your server, put your own backend in
front of geo-server and point `endpoint` there.

## Step 3: Register the files the map draws

Hosts compute their data. geo-server stores it, validates it and serves it as tiles and rows. There are
three kinds of thing to register, and each returns an ID that the model then uses:

- **Vector and raster datasets** (`ds_...`). Upload a file, or register a `s3://` or `https://` URL that
  you already host. Use `kind` `vector` for GeoParquet, GeoJSON and similar, and `raster` for COG files.
  Uploads are converted to GeoParquet and PMTiles. Uploading a file:

  ```sh
  curl -s -X POST http://127.0.0.1:8080/v1/datasets \
    -H "Authorization: Bearer <token>" \
    -F kind=vector -F file=@wards.geojson
  ```

  Registering a URL you host (the file is read to check it, not copied):

  ```sh
  curl -s -X POST http://127.0.0.1:8080/v1/datasets \
    -H "Authorization: Bearer <token>" -H "Content-Type: application/json" \
    -d '{"url": "https://files.example.com/wards.parquet", "kind": "vector", "ttl_days": 30}'
  ```

- **Projections** (`proj_...`). Compute the projection in your code, write it to a file that follows the
  [projection contract](projection-contract.md), publish the file at an `http://` or `https://` URL, and
  register it with `POST /v1/projections`. geo-server checks the file against the contract and does not
  run any projection method itself. The contract's
  [how-to](projection-contract.md#how-hosts-compute-and-register-projections) has the request.

- **Boundaries** (`bnd_...`). Reference geographies such as wards or ZCTAs, keyed by code. Register them
  once per country and level. See [geographies](geographies.md).

Datasets expire after `ttl_days` unless you pin them. [Storage](storage.md) explains where the files
live, the time to live and pinning.

## Step 4: Give the model the prompt fragment and the tools

geo-server writes the prompt fragment for the components you allow, and the tool definitions in the
OpenAI format. Both come from the same server, so they match the components you installed. The prompt
fragment is the same text for the same components, so cache it as a prompt prefix.

The model loop below calls an OpenAI-compatible endpoint with `fetch`. It sends the prompt and the tools,
runs each tool call on geo-server with the host's token, and returns the model's final text, which is
OpenUI Lang. No LLM SDK is needed. The main tools are `list_datasets`, `describe_dataset`, `run_sql` and
`spatial_join`; [the LLM surface](llm-surface.md) lists all of them with their arguments and results.

<!-- snippet: examples/host-app/src/integration/tool-loop.ts -->
```ts
// Step 4 of docs/integration.md: the host's model loop against an OpenAI-compatible endpoint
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

Two rules the loop relies on. The model never writes geometry: its components take a dataset ID or a SQL
string, and geo-server rejects coordinates. And `run_sql` is read-only: the host's token decides which
datasets the query may read.

## Step 5: Render the answer

The model's final text is OpenUI Lang. Pass it to the `MapAnswer` component from step 2. A map answer looks
like this, from the example fixture `examples/host-app/fixtures/GeoMap.oui`:

<!-- snippet: examples/host-app/fixtures/GeoMap.oui -->
```text
wards = VectorLayer("wards", "ds_wards", "change_pct", "diverging", [-5, 0, 10, 20])
legend = MapLegend("Change in change_pct", "wards", "%")
root = GeoMap([36.9, -1.3], 9, "light", [wards, legend])
```
<!-- /snippet -->

`VectorLayer` colours a dataset's features by a column, and `MapLegend` explains the colours. Every component
and its props are in [components](components.md). Each prop's type comes from the public contract, so the renderer reports an
answer that breaks it through `onError` instead of drawing it wrongly.

Run the loop from step 4 on your backend, because it holds the model endpoint and the token. Send the
returned text to the browser, and render it there with `MapAnswer`. The browser then loads tiles and rows
from geo-server with the token that `GeoProvider` holds.

## Levdex as host

Levdex, the first host, keeps the geo-server token on its API and never in the browser. Its API serves
geo-server at `/geo/{path}` and checks each request against the signed-in user's study before it forwards
it. The browser's `GeoProvider` calls that proxy with the session cookie and a study header, and no
`Authorization` header.

- **Token.** The host's token lives in the API's environment (`LEVDEX_GEO_TOKEN`, matching the `host=token`
  entry in `GEO_SERVER_TOKEN`). The browser never sees it.
- **Tile URLs.** Set `GEO_PUBLIC_URL` to the proxy's public address (in Levdex's compose file,
  `http://localhost:8000/geo`), so TileJSON points tile requests back through the proxy. Signed tile URLs
  (`exp`, `host`, `sig`) are passed through without a token, as the signature checks them.
- **Package.** Levdex installs `@levdex/openui-geo` (0.3.0 at the time of writing) and imports
  `@levdex/openui-geo/core` for `GeoProvider` and `@levdex/openui-geo/openui` for `geoComponents`.
- **Prompt and tools.** The API fetches `/v1/llm/prompt` and `/v1/llm/tools` from geo-server and wraps each
  tool with a `geo_` prefix, so a geo tool can't clash with a host tool of the same name.

## Troubleshooting

- **401 from geo-server.** The bearer token does not match an entry in `GEO_SERVER_TOKEN`. Use the token
  without the `host=` prefix in the `Authorization` header.
- **The browser cannot reach geo-server.** Add your app's origin to `GEO_CORS_ORIGINS` (exact origins, no `*`).
- **TileJSON points at the wrong host.** Set `GEO_PUBLIC_URL` to the URL clients use.
- **The raster layer shows nothing.** geo-server calls the TiTiler sidecar at `GEO_RASTER_URL`. `/health` reports
  `raster: down` when the sidecar is not answering.
- **A component shows a validation error.** The answer broke a prop rule from [components](components.md).
  Fix the prop; the examples in that file are valid.

## Next

- [Storage](storage.md): where the files live, the time to live and pinning.
- [Geographies](geographies.md): boundary catalogue, codes and matching.
- [Projection contract](projection-contract.md): how to compute and register projections.
- [Components](components.md) and the [API reference](api.md), both generated from the code.
