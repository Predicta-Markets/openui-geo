// One recording is one question's whole conversation: the messages sent, every tool call with the
// result geo-server gave, the final Lang and the token usage. Replay reads these and validates them.
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

export interface ChatMessage {
  role: "system" | "user" | "assistant" | "tool";
  content: string | null;
  tool_calls?: Array<{ id: string; type: "function"; function: { name: string; arguments: string } }>;
  tool_call_id?: string;
}

export interface ToolCallRecord {
  id: string;
  name: string;
  /** The arguments as sent, after placeholders were resolved to dataset IDs. */
  arguments: string;
  /** HTTP status from geo-server. A failed call is recorded too. */
  status: number;
  result: unknown;
}

export interface Usage {
  input_tokens: number;
  output_tokens: number;
  /** `provider`: the endpoint's own count. `estimated`: counted with js-tiktoken. */
  usage_source: "provider" | "estimated";
}

export interface Recording {
  id: string;
  question: string;
  category: string;
  /** True for the seed set, whose assistant turns were written by hand. The first live run replaces them. */
  synthetic: boolean;
  mode: "live" | "scripted";
  /** The model that answered: the endpoint's model name, or `scripted`. */
  model: string;
  /** The dataset names the question uses, resolved to the IDs of this run. */
  datasets: Record<string, string>;
  /** The `list_datasets` result of this run: the IDs the answer may use. */
  list_datasets: { datasets: Array<{ id: string; kind: string; brief: string }> };
  messages: ChatMessage[];
  tool_calls: ToolCallRecord[];
  /** The final Lang, or "" when the answer draws no map. */
  lang: string;
  /** The final text of the answer, Lang or not. */
  text: string;
  usage: Usage;
}

export function recordingPath(dir: string, id: string): string {
  return join(dir, `${id}.json`);
}

export function writeRecording(dir: string, rec: Recording): string {
  mkdirSync(dir, { recursive: true });
  const path = recordingPath(dir, rec.id);
  writeFileSync(path, `${JSON.stringify(rec, null, 2)}\n`);
  return path;
}

/** Every recording in `dir`, keyed by question ID. A recording whose `id` differs from its file name is an error. */
export function readRecordings(dir: string): Map<string, Recording> {
  const out = new Map<string, Recording>();
  if (!existsSync(dir)) return out;
  for (const file of readdirSync(dir).filter((f) => f.endsWith(".json")).sort()) {
    const rec = JSON.parse(readFileSync(join(dir, file), "utf8")) as Recording;
    if (`${rec.id}.json` !== file) throw new Error(`${file} holds the recording of ${rec.id}`);
    out.set(rec.id, rec);
  }
  return out;
}
