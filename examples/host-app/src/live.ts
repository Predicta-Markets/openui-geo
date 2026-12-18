// Optional live mode (off by default). Only loaded when VITE_LLM_BASE_URL and VITE_LLM_MODEL are set,
// through a dynamic import in App.tsx, so the e2e screens never reach this file. The prompt box asks
// any OpenAI-compatible endpoint for an answer, using the system prompt from geo-server, and feeds the
// streamed text to the Renderer. Tests never call a model.
import { Renderer, type Library } from "@openuidev/react-lang";
import { getGeoPrompt } from "@predicta-markets/openui-geo/core";
import { createElement, useState } from "react";

/** The geo components the model may write. Every one is registered in geoComponents. */
const COMPONENTS = ["GeoMap", "VectorLayer", "RasterLayer", "PointLayer", "MapLegend", "LayerControl", "GeographyMatchReview"];

const BASE_URL: string = import.meta.env.VITE_LLM_BASE_URL ?? "";
const MODEL: string = import.meta.env.VITE_LLM_MODEL ?? "";

/** Reads an SSE body and calls `onText` with the text so far, after each content delta. */
async function readStream(body: ReadableStream<Uint8Array>, onText: (text: string) => void): Promise<void> {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  let text = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const lines = buffer.split("\n");
    buffer = lines.pop() ?? "";
    for (const line of lines) {
      if (!line.startsWith("data:")) continue;
      const data = line.slice(5).trim();
      if (data === "" || data === "[DONE]") continue;
      const delta = (JSON.parse(data) as { choices?: { delta?: { content?: string } }[] }).choices?.[0]?.delta?.content;
      if (delta) {
        text += delta;
        onText(text);
      }
    }
  }
}

/** A prompt box and the answer it streams, rendered with the library. */
export function LivePanel({ library }: { library: Library }) {
  const [prompt, setPrompt] = useState("");
  const [response, setResponse] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function ask() {
    setBusy(true);
    setError(null);
    setResponse("");
    try {
      const system = await getGeoPrompt("", COMPONENTS);
      const res = await fetch(`${BASE_URL.replace(/\/+$/, "")}/chat/completions`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          model: MODEL,
          stream: true,
          messages: [
            { role: "system", content: system },
            { role: "user", content: prompt },
          ],
        }),
      });
      if (!res.ok || !res.body) throw new Error(`The model answered with HTTP ${res.status}.`);
      await readStream(res.body, setResponse);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return createElement(
    "section",
    { className: "live", "aria-label": "Live mode" },
    createElement("textarea", {
      value: prompt,
      onChange: (e: { target: { value: string } }) => setPrompt(e.target.value),
      placeholder: "Ask for a map",
      rows: 2,
    }),
    createElement("button", { type: "button", onClick: () => void ask(), disabled: busy || prompt.trim() === "" }, "Ask"),
    error ? createElement("p", { role: "alert" }, error) : null,
    response ? createElement("div", { className: "render" }, createElement(Renderer, { response, library, isStreaming: busy })) : null,
  );
}
