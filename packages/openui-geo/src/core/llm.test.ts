import { describe, expect, it, vi } from "vitest";
import { GeoError } from "./errors";
import { getGeoPrompt, getGeoTools } from "./llm";

function fakeFetch(response: () => Response) {
  const calls: { url: string; init: RequestInit }[] = [];
  const fetchImpl = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    calls.push({ url: String(input), init: init ?? {} });
    return response();
  });
  return { fetchImpl: fetchImpl as unknown as typeof fetch, calls };
}

const text = (body: string, status = 200) =>
  new Response(body, { status, headers: { "content-type": "text/plain; charset=utf-8" } });
const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

describe("getGeoPrompt", () => {
  it("asks for the named components with the bearer token and returns the text", async () => {
    const { fetchImpl, calls } = fakeFetch(() => text("Map components, contract 0.0.0."));
    const out = await getGeoPrompt("https://geo.test/", ["GeoMap", "VectorLayer"], { token: "tok", fetch: fetchImpl });
    expect(out).toBe("Map components, contract 0.0.0.");
    expect(calls[0]!.url).toBe("https://geo.test/v1/llm/prompt?components=GeoMap%2CVectorLayer");
    expect((calls[0]!.init.headers as Record<string, string>).Authorization).toBe("Bearer tok");
  });

  it("throws the server's error code for an unknown component", async () => {
    const { fetchImpl } = fakeFetch(() =>
      json({ error: { code: "bad_request", message: "Unknown component: Nope.", detail: null } }, 400),
    );
    const err = await getGeoPrompt("https://geo.test", ["Nope"], { fetch: fetchImpl }).catch((e) => e);
    expect(err).toBeInstanceOf(GeoError);
    expect(err.code).toBe("bad_request");
    expect(err.status).toBe(400);
  });

  it("reports a network failure as a GeoError", async () => {
    const fetchImpl = vi.fn(async () => {
      throw new TypeError("fetch failed");
    }) as unknown as typeof fetch;
    await expect(getGeoPrompt("https://geo.test", ["GeoMap"], { fetch: fetchImpl })).rejects.toMatchObject({
      code: "network",
    });
  });
});

describe("getGeoTools", () => {
  it("defaults to the openai format and asks for it in the query", async () => {
    const tools = [{ type: "function", function: { name: "run_sql", description: "x", parameters: {} } }];
    const { fetchImpl, calls } = fakeFetch(() => json(tools));
    const out = await getGeoTools("https://geo.test", "openai", { fetch: fetchImpl });
    expect(out).toEqual(tools);
    expect(calls[0]!.url).toBe("https://geo.test/v1/llm/tools?format=openai");
  });

  it("passes the anthropic and mcp formats through", async () => {
    const { fetchImpl, calls } = fakeFetch(() => json([{ name: "run_sql" }]));
    await getGeoTools("https://geo.test/", "anthropic", { fetch: fetchImpl });
    await getGeoTools("https://geo.test/", "mcp", { fetch: fetchImpl });
    expect(calls.map((c) => c.url)).toEqual([
      "https://geo.test/v1/llm/tools?format=anthropic",
      "https://geo.test/v1/llm/tools?format=mcp",
    ]);
  });

  it("rejects an answer that is not a tool list", async () => {
    const { fetchImpl } = fakeFetch(() => json({ tools: [] }));
    await expect(getGeoTools("https://geo.test", "openai", { fetch: fetchImpl })).rejects.toMatchObject({
      code: "invalid_response",
    });
  });
});
