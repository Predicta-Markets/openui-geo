// The conversation loop shared by the live and scripted modes. Both start from the same session (the
// fragment, tools and briefs geo-server gives) and both execute tool calls through geo-server. They
// differ only in where an assistant turn comes from: the endpoint (live) or a hand-written script.
import { readFileSync } from "node:fs";
import { parse } from "yaml";
import { type GeoConnection, callTool, fetchBrief, fetchFragment, fetchTools, listDatasets } from "./geo";
import type { ChatMessage, Recording, ToolCallRecord, Usage } from "./recording";
import type { Question } from "./questions";
import { countTokens } from "./tokens";
import { inputTokens, outputTokens } from "./transcript";
import type { Snapshots } from "./snapshots";

/** The components the eval sends: one per line in testdata/llm/eval-components.txt. */
export function readComponents(file: string): string[] {
  return readFileSync(file, "utf8")
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l !== "");
}

export class MissingDatasetError extends Error {}

export interface Session {
  fragment: string;
  tools: unknown[];
  datasets: Record<string, string>;
  listDatasets: Recording["list_datasets"];
  messages: ChatMessage[];
}

/**
 * Starts a conversation for one question: the fragment and the briefs of the datasets it names, as
 * the system message, then the question. Dataset names become IDs here, from the live registry.
 */
export async function startSession(
  conn: GeoConnection,
  question: Question,
  components: readonly string[],
): Promise<Session> {
  const registered = await listDatasets(conn);
  const byName = new Map(registered.map((d) => [d.name, d.id]));
  const datasets: Record<string, string> = {};
  for (const name of question.datasets) {
    const id = byName.get(name);
    if (!id) throw new MissingDatasetError(`dataset ${name} is not registered on this server. Run the seed step: pnpm -C eval seed.`);
    datasets[name] = id;
  }

  const fragment = await fetchFragment(conn, components);
  const tools = await fetchTools(conn);
  const list = await callTool(conn, "list_datasets", {});
  if (list.status !== 200) throw new Error(`list_datasets answered ${list.status}`);

  const briefLines: string[] = [];
  for (const [name, id] of Object.entries(datasets)) {
    const brief = (await fetchBrief(conn, id)) as { brief?: string };
    briefLines.push(`- ${id} (${name}): ${brief.brief ?? ""}`);
  }
  const system = briefLines.length
    ? `${fragment}\nDatasets you can use. Refer to one by its ID:\n${briefLines.join("\n")}\n`
    : fragment;

  return {
    fragment,
    tools,
    datasets,
    listDatasets: list.body as Recording["list_datasets"],
    messages: [
      { role: "system", content: system },
      { role: "user", content: question.question },
    ],
  };
}

/** Pulls the Lang out of an answer: the body of a code fence, or the whole answer when it is Lang already. */
export function extractLang(content: string): string {
  const fenced = content.match(/```[a-zA-Z]*\s*\n([\s\S]*?)```/);
  const body = (fenced ? fenced[1]! : content).trim();
  return /^\s*root\s*=/m.test(body) ? body : "";
}

export interface FinalAnswer {
  lang: string;
  text: string;
  usage: Usage;
}

/** Writes the recording of a finished conversation. Usage is counted here when the endpoint gave none. */
export function toRecording(
  question: Question,
  session: Session,
  meta: { mode: Recording["mode"]; model: string; synthetic: boolean },
  toolCalls: ToolCallRecord[],
  answer: FinalAnswer,
  snap: Snapshots,
): Recording {
  return {
    id: question.id,
    question: question.question,
    category: question.category,
    synthetic: meta.synthetic,
    mode: meta.mode,
    model: meta.model,
    datasets: session.datasets,
    list_datasets: session.listDatasets,
    messages: session.messages,
    tool_calls: toolCalls,
    lang: answer.lang,
    text: answer.text,
    usage: answer.usage,
  };
}

/** Estimated usage, counted with js-tiktoken from the snapshots and the recorded messages. */
export function estimatedUsage(session: Session, snap: Snapshots, output: number): Usage {
  const rec = { messages: session.messages } as Recording;
  return { input_tokens: inputTokens(rec, snap), output_tokens: output, usage_source: "estimated" };
}

// ---- scripted turns --------------------------------------------------------------------------

export interface ScriptToolCall {
  name: string;
  arguments?: unknown;
}

export interface ScriptTurn {
  tool_calls?: ScriptToolCall[];
  lang?: string;
  text?: string;
}

export interface Script {
  turns: ScriptTurn[];
}

export function loadScript(file: string): Script {
  const doc = parse(readFileSync(file, "utf8")) as Partial<Script> | null;
  if (!doc || !Array.isArray(doc.turns) || doc.turns.length === 0) {
    throw new Error(`${file}: expected a turns list`);
  }
  doc.turns.forEach((t, i) => {
    const hasCalls = Array.isArray(t.tool_calls) && t.tool_calls.length > 0;
    const hasFinal = t.lang !== undefined || t.text !== undefined;
    if (hasCalls === hasFinal) throw new Error(`${file}: turn ${i + 1} is either tool_calls or a final lang/text`);
  });
  if (doc.turns[doc.turns.length - 1]!.tool_calls) {
    throw new Error(`${file}: the last turn must be a final answer`);
  }
  return doc as Script;
}

/** Replaces `{{ds:name}}` with the ID of that dataset in this run. An unknown name is an error. */
export function resolvePlaceholders(text: string, datasets: Record<string, string>): string {
  return text.replace(/\{\{ds:([A-Za-z0-9_-]+)\}\}/g, (_, name: string) => {
    const id = datasets[name];
    if (!id) throw new Error(`placeholder {{ds:${name}}} names a dataset the question does not use`);
    return id;
  });
}

/** Runs a scripted conversation against geo-server: the turns come from the script, the results from the server. */
export async function runScripted(
  conn: GeoConnection,
  question: Question,
  script: Script,
  session: Session,
  snap: Snapshots,
): Promise<Recording> {
  const toolCalls: ToolCallRecord[] = [];
  let answer: FinalAnswer | undefined;
  let output = 0;
  for (const [turnIndex, turn] of script.turns.entries()) {
    if (turn.tool_calls) {
      const calls = turn.tool_calls.map((c, j) => ({
        id: `call_${turnIndex + 1}_${j + 1}`,
        name: c.name,
        arguments: resolvePlaceholders(JSON.stringify(c.arguments ?? {}), session.datasets),
      }));
      session.messages.push({
        role: "assistant",
        content: null,
        tool_calls: calls.map((c) => ({ id: c.id, type: "function", function: { name: c.name, arguments: c.arguments } })),
      });
      output += countTokens(calls.map((c) => c.arguments).join("\n"));
      for (const c of calls) {
        const res = await callTool(conn, c.name, JSON.parse(c.arguments));
        toolCalls.push({ id: c.id, name: c.name, arguments: c.arguments, status: res.status, result: res.body });
        session.messages.push({ role: "tool", tool_call_id: c.id, content: JSON.stringify(res.body) });
      }
      continue;
    }
    const lang = resolvePlaceholders(turn.lang ?? "", session.datasets).trim();
    const text = (turn.text ?? "").trim();
    const content = lang !== "" ? lang : text;
    session.messages.push({ role: "assistant", content });
    output += countTokens(content);
    answer = { lang, text: lang !== "" ? "" : text, usage: { input_tokens: 0, output_tokens: 0, usage_source: "estimated" } };
  }
  if (!answer) throw new Error(`${question.id}: the script has no final answer`);
  const rec = toRecording(
    question,
    session,
    { mode: "scripted", model: "scripted", synthetic: true },
    toolCalls,
    answer,
    snap,
  );
  rec.usage = estimatedUsage(session, snap, output);
  return rec;
}

// ---- live turns --------------------------------------------------------------------------------

export interface LiveConfig {
  baseUrl: string;
  model: string;
  apiKey?: string;
  maxSteps?: number;
}

interface ChatChoice {
  message: { content: string | null; tool_calls?: ChatMessage["tool_calls"] };
}

interface ChatResponse {
  choices: ChatChoice[];
  usage?: { prompt_tokens?: number; completion_tokens?: number };
}

async function chat(cfg: LiveConfig, messages: ChatMessage[], tools: unknown[]): Promise<ChatResponse> {
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  if (cfg.apiKey) headers.Authorization = `Bearer ${cfg.apiKey}`;
  const url = `${cfg.baseUrl.replace(/\/+$/, "")}/chat/completions`;
  const res = await fetch(url, {
    method: "POST",
    headers,
    body: JSON.stringify({ model: cfg.model, messages, tools, tool_choice: "auto", temperature: 0 }),
  });
  if (!res.ok) throw new Error(`the model endpoint answered ${res.status}: ${await res.text()}`);
  return (await res.json()) as ChatResponse;
}

/** Runs one live conversation: the endpoint answers, tool calls go to geo-server, until the model gives an answer. */
export async function runLive(
  conn: GeoConnection,
  cfg: LiveConfig,
  question: Question,
  session: Session,
  snap: Snapshots,
): Promise<Recording> {
  const maxSteps = cfg.maxSteps ?? 8;
  const toolCalls: ToolCallRecord[] = [];
  let input = 0;
  let output = 0;
  let reported = false;
  for (let step = 0; step < maxSteps; step++) {
    const body = await chat(cfg, session.messages, session.tools);
    const message = body.choices[0]?.message;
    if (!message) throw new Error(`${question.id}: the endpoint returned no message`);
    if (body.usage) {
      reported = true;
      input += body.usage.prompt_tokens ?? 0;
      output += body.usage.completion_tokens ?? 0;
    }
    if (message.tool_calls && message.tool_calls.length > 0) {
      session.messages.push({ role: "assistant", content: message.content ?? null, tool_calls: message.tool_calls });
      for (const call of message.tool_calls) {
        const name = call.function.name;
        let res: { status: number; body: unknown };
        try {
          res = await callTool(conn, name, JSON.parse(call.function.arguments || "{}"));
        } catch (err) {
          res = { status: 400, body: { error: { code: "bad_request", message: String(err) } } };
        }
        toolCalls.push({ id: call.id, name, arguments: call.function.arguments, status: res.status, result: res.body });
        session.messages.push({ role: "tool", tool_call_id: call.id, content: JSON.stringify(res.body) });
      }
      continue;
    }
    const content = message.content ?? "";
    const lang = extractLang(content);
    session.messages.push({ role: "assistant", content });
    const answer: FinalAnswer = {
      lang,
      text: lang !== "" ? "" : content.trim(),
      usage: reported
        ? { input_tokens: input, output_tokens: output, usage_source: "provider" }
        : estimatedUsage(session, snap, outputTokens({ messages: session.messages } as Recording)),
    };
    return toRecording(question, session, { mode: "live", model: cfg.model, synthetic: false }, toolCalls, answer, snap);
  }
  throw new Error(`${question.id}: no answer within ${maxSteps} model turns`);
}
