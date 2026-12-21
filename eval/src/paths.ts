import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** The eval package directory (eval/). */
export const EVAL_DIR = join(dirname(fileURLToPath(import.meta.url)), "..");
export const REPO_ROOT = join(EVAL_DIR, "..");

export const QUESTIONS_FILE = join(EVAL_DIR, "questions.yaml");
export const RECORDINGS_DIR = join(EVAL_DIR, "recordings");
export const SCRIPTED_DIR = join(EVAL_DIR, "scripted");
export const BASELINE_FILE = join(EVAL_DIR, "baseline.json");
export const REPORT_FILE = join(EVAL_DIR, "report.md");

/** The committed snapshots the replay counts from (kept equal to geo-server's output by a Rust test). */
export const SNAPSHOTS_DIR = join(REPO_ROOT, "testdata", "llm");
