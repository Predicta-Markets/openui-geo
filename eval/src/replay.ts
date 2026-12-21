// Replay: reads the recordings only (no network, no model, no server), validates each answer with the
// real components, and measures the prompt from the committed snapshots. `--check` compares the
// result with the committed baseline.
import { readFileSync, writeFileSync } from "node:fs";
import { type Question, loadQuestions } from "./questions";
import { readRecordings, type Recording } from "./recording";
import { type Snapshots, type SnapshotSizes, loadSnapshots, snapshotSizes } from "./snapshots";
import { TOKENIZER } from "./tokens";
import { inputTokens, outputTokens } from "./transcript";
import { type Reason, type Verdict, validateLang } from "./validate";

export interface Row {
  id: string;
  category: string;
  expect: Question["expect"];
  pass: boolean;
  reason?: Reason;
  message: string;
  components: string[];
  input_tokens: number;
  output_tokens: number;
  recorded: Recording["usage"];
  tool_calls: Recording["tool_calls"];
}

export interface Metrics extends SnapshotSizes {
  synthetic: boolean;
  tokenizer: typeof TOKENIZER;
  questions: number;
  passed: number;
  pass_rate: number;
  mean_input_tokens: number;
}

export interface ReplayResult {
  rows: Row[];
  metrics: Metrics;
  /** Problems with the recordings themselves (a missing question, a recording that does not belong to one). */
  problems: string[];
}

export interface ReplayOptions {
  questionsFile: string;
  recordingsDir: string;
  snapshotsDir: string;
  /** Snapshot text to use instead of the committed files (the tests grow a snapshot with this). */
  snapshots?: Snapshots;
}

const round = (n: number, places: number) => Math.round(n * 10 ** places) / 10 ** places;

export function replay(opts: ReplayOptions): ReplayResult {
  const questions = loadQuestions(opts.questionsFile);
  const recordings = readRecordings(opts.recordingsDir);
  const snap = opts.snapshots ?? loadSnapshots(opts.snapshotsDir);
  const sizes = snapshotSizes(snap);
  const problems: string[] = [];

  for (const id of recordings.keys()) {
    if (!questions.some((q) => q.id === id)) problems.push(`recording ${id} has no question in the set`);
  }

  const rows: Row[] = [];
  for (const q of questions) {
    const rec = recordings.get(q.id);
    if (!rec) {
      problems.push(`question ${q.id} has no recording`);
      continue;
    }
    const known = rec.list_datasets.datasets.map((d) => d.id);
    const verdict: Verdict = validateLang({ lang: rec.lang, expect: q.expect, knownDatasetIds: known });
    rows.push({
      id: q.id,
      category: q.category,
      expect: q.expect,
      pass: verdict.pass,
      reason: verdict.reason,
      message: verdict.message,
      components: verdict.components,
      input_tokens: inputTokens(rec, snap),
      output_tokens: outputTokens(rec),
      recorded: rec.usage,
      tool_calls: rec.tool_calls,
    });
  }

  const passed = rows.filter((r) => r.pass).length;
  const total = rows.length;
  const metrics: Metrics = {
    synthetic: [...recordings.values()].every((r) => r.synthetic),
    tokenizer: TOKENIZER,
    questions: total,
    passed,
    pass_rate: total === 0 ? 0 : round(passed / total, 4),
    ...sizes,
    mean_input_tokens: total === 0 ? 0 : round(rows.reduce((s, r) => s + r.input_tokens, 0) / total, 1),
  };
  return { rows, metrics, problems };
}

export type Baseline = Pick<
  Metrics,
  | "synthetic"
  | "tokenizer"
  | "questions"
  | "passed"
  | "pass_rate"
  | "fragment_chars"
  | "fragment_tokens"
  | "tool_json_chars"
  | "tool_json_tokens"
  | "reference_fragment_chars"
  | "mean_input_tokens"
>;

/** Growth the gate allows on a size: the committed baseline plus 5%. */
export const GROWTH_ALLOWANCE = 0.05;

/** Metrics that may not grow past the baseline plus the allowance. */
const SIZE_KEYS = ["fragment_chars", "fragment_tokens", "tool_json_tokens", "mean_input_tokens"] as const;

/** The failures of the current metrics against the committed baseline. An empty list passes. */
export function checkAgainstBaseline(current: Metrics, baseline: Baseline): string[] {
  const failures: string[] = [];
  if (current.questions !== baseline.questions) {
    failures.push(`the question count changed from ${baseline.questions} to ${current.questions}; refresh the baseline`);
  }
  if (current.pass_rate < baseline.pass_rate) {
    failures.push(`pass rate fell from ${baseline.pass_rate} to ${current.pass_rate}`);
  }
  for (const key of SIZE_KEYS) {
    const limit = baseline[key] * (1 + GROWTH_ALLOWANCE);
    if (current[key] > limit) {
      failures.push(
        `${key} grew from ${baseline[key]} to ${current[key]} (the limit is ${round(limit, 1)}, baseline plus 5%)`,
      );
    }
  }
  return failures;
}

export function readBaseline(file: string): Baseline {
  return JSON.parse(readFileSync(file, "utf8")) as Baseline;
}

export function writeBaseline(file: string, metrics: Metrics): void {
  const { synthetic, tokenizer, questions, passed, pass_rate, fragment_chars, fragment_tokens, tool_json_chars, tool_json_tokens, reference_fragment_chars, mean_input_tokens } = metrics;
  const baseline: Baseline = {
    synthetic,
    tokenizer,
    questions,
    passed,
    pass_rate,
    fragment_chars,
    fragment_tokens,
    tool_json_chars,
    tool_json_tokens,
    reference_fragment_chars,
    mean_input_tokens,
  };
  writeFileSync(file, `${JSON.stringify(baseline, null, 2)}\n`);
}
