// The evaluation runner.
//
//   tsx run.ts --mode replay [--check] [--write-baseline]   read recordings, validate, measure (CI runs this)
//   tsx run.ts --mode scripted [--only <id>]                 run the hand-written scripts against geo-server, record
//   tsx run.ts --mode live [--only <id>] [--screenshots]     run the model endpoint against geo-server, record (manual)
//                                                            --screenshots draws each answer on the host app (EVAL_HOST_URL)
//
// Replay needs no network, no model and no server. Live needs EVAL_LLM_BASE_URL, EVAL_LLM_MODEL,
// GEO_SERVER_URL and GEO_SERVER_TOKEN, and an optional EVAL_LLM_API_KEY. It never guesses an endpoint.
import { existsSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { connectionFromEnv } from "./src/geo";
import { loadQuestions, type Question } from "./src/questions";
import { readComponents, loadScript, runLive, runScripted, startSession, MissingDatasetError } from "./src/runner";
import { checkAgainstBaseline, readBaseline, replay, writeBaseline } from "./src/replay";
import { renderReport } from "./src/report";
import { loadSnapshots } from "./src/snapshots";
import { writeRecording } from "./src/recording";
import {
  BASELINE_FILE,
  QUESTIONS_FILE,
  RECORDINGS_DIR,
  REPORT_FILE,
  REPO_ROOT,
  SCRIPTED_DIR,
  SNAPSHOTS_DIR,
} from "./src/paths";
import { writeFileSync } from "node:fs";
import { validateLang } from "./src/validate";
import { screenshotAnswer } from "./src/screenshot";

const COMPONENTS_FILE = join(REPO_ROOT, "testdata", "llm", "eval-components.txt");

function fail(message: string): never {
  console.error(message);
  process.exit(1);
}

function selected(questions: Question[], only: string | undefined): Question[] {
  if (!only) return questions;
  const ids = new Set(only.split(",").map((s) => s.trim()));
  const picked = questions.filter((q) => ids.has(q.id));
  const missing = [...ids].filter((id) => !picked.some((q) => q.id === id));
  if (missing.length > 0) fail(`no such question: ${missing.join(", ")}`);
  return picked;
}

function runReplay(check: boolean, writeBase: boolean): void {
  const result = replay({ questionsFile: QUESTIONS_FILE, recordingsDir: RECORDINGS_DIR, snapshotsDir: SNAPSHOTS_DIR });
  if (writeBase) writeBaseline(BASELINE_FILE, result.metrics);
  const baseline = existsSync(BASELINE_FILE) ? readBaseline(BASELINE_FILE) : undefined;
  writeFileSync(REPORT_FILE, renderReport(result, baseline));

  const passed = result.rows.filter((r) => r.pass);
  console.log(`replay: ${passed.length} of ${result.metrics.questions} answers pass (${result.metrics.pass_rate * 100}%)`);
  for (const r of result.rows.filter((row) => !row.pass)) console.log(`  fail ${r.id}: ${r.reason}: ${r.message}`);
  for (const p of result.problems) console.log(`  problem: ${p}`);
  console.log(`sizes: fragment ${result.metrics.fragment_tokens} tokens, tools ${result.metrics.tool_json_tokens} tokens, mean input ${result.metrics.mean_input_tokens} tokens`);
  console.log(`report written to ${REPORT_FILE}`);
  if (writeBase) console.log(`baseline written to ${BASELINE_FILE}`);

  if (!check) return;
  const failures = [...result.problems];
  if (!baseline) {
    failures.push(`no baseline at ${BASELINE_FILE}; run replay with --write-baseline once and commit it`);
  } else {
    failures.push(...checkAgainstBaseline(result.metrics, baseline));
  }
  if (failures.length > 0) {
    console.error("check failed:");
    for (const f of failures) console.error(`  ${f}`);
    process.exit(1);
  }
  console.log("check passed: no pass-rate drop and no size growth past the baseline plus 5%");
}

async function runScriptedMode(only: string | undefined): Promise<void> {
  const conn = (() => {
    try {
      return connectionFromEnv();
    } catch (err) {
      return fail(String(err instanceof Error ? err.message : err));
    }
  })();
  const questions = selected(loadQuestions(QUESTIONS_FILE), only);
  const components = readComponents(COMPONENTS_FILE);
  const snap = loadSnapshots(SNAPSHOTS_DIR);
  for (const q of questions) {
    const scriptFile = join(SCRIPTED_DIR, `${q.id}.yaml`);
    if (!existsSync(scriptFile)) fail(`no script for ${q.id}: expected ${scriptFile}`);
    try {
      const session = await startSession(conn, q, components);
      const rec = await runScripted(conn, q, loadScript(scriptFile), session, snap);
      const verdict = validateLang({ lang: rec.lang, expect: q.expect, knownDatasetIds: rec.list_datasets.datasets.map((d) => d.id) });
      writeRecording(RECORDINGS_DIR, rec);
      console.log(`${q.id}: ${verdict.pass ? "pass" : `fail (${verdict.reason})`}`);
    } catch (err) {
      if (err instanceof MissingDatasetError) fail(err.message);
      throw err;
    }
  }
}

async function runLiveMode(only: string | undefined, screenshots: boolean): Promise<void> {
  const missing = ["EVAL_LLM_BASE_URL", "EVAL_LLM_MODEL", "GEO_SERVER_URL", "GEO_SERVER_TOKEN"].filter((k) => !process.env[k]);
  if (missing.length > 0) {
    fail(
      `Live mode needs ${missing.join(", ")}. EVAL_LLM_BASE_URL and EVAL_LLM_MODEL are the host's OpenAI-compatible endpoint; GEO_SERVER_URL and GEO_SERVER_TOKEN are geo-server and the host's token. Live runs are a manual step: see eval/README.md.`,
    );
  }
  const conn = connectionFromEnv();
  const cfg = {
    baseUrl: process.env.EVAL_LLM_BASE_URL!,
    model: process.env.EVAL_LLM_MODEL!,
    apiKey: process.env.EVAL_LLM_API_KEY || undefined,
  };
  const components = readComponents(COMPONENTS_FILE);
  const snap = loadSnapshots(SNAPSHOTS_DIR);
  for (const q of selected(loadQuestions(QUESTIONS_FILE), only)) {
    try {
      const session = await startSession(conn, q, components);
      const rec = await runLive(conn, cfg, q, session, snap);
      const verdict = validateLang({ lang: rec.lang, expect: q.expect, knownDatasetIds: rec.list_datasets.datasets.map((d) => d.id) });
      writeRecording(RECORDINGS_DIR, rec);
      console.log(`${q.id}: ${verdict.pass ? "pass" : `fail (${verdict.reason})`}`);
      if (screenshots && rec.lang !== "") {
        const hostUrl = process.env.EVAL_HOST_URL ?? "http://localhost:5173";
        console.log(`  screenshot: ${await screenshotAnswer({ hostUrl, id: q.id, lang: rec.lang })}`);
      }
    } catch (err) {
      if (err instanceof MissingDatasetError) fail(err.message);
      throw err;
    }
  }
}

async function main(): Promise<void> {
  const { values } = parseArgs({
    options: {
      mode: { type: "string", default: "replay" },
      check: { type: "boolean", default: false },
      "write-baseline": { type: "boolean", default: false },
      only: { type: "string" },
      screenshots: { type: "boolean", default: false },
    },
    strict: true,
  });
  switch (values.mode) {
    case "replay":
      runReplay(values.check ?? false, values["write-baseline"] ?? false);
      return;
    case "scripted":
      await runScriptedMode(values.only);
      return;
    case "live":
      await runLiveMode(values.only, values.screenshots ?? false);
      return;
    default:
      fail(`unknown mode ${values.mode}: use live, scripted or replay`);
  }
}

main().catch((err: unknown) => {
  console.error(err instanceof Error ? err.message : err);
  process.exit(1);
});
