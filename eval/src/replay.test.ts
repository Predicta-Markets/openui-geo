import { cpSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { BASELINE_FILE, QUESTIONS_FILE, RECORDINGS_DIR, SNAPSHOTS_DIR } from "./paths";
import { checkAgainstBaseline, readBaseline, replay, type Baseline } from "./replay";
import { loadSnapshots } from "./snapshots";

const committed = () => replay({ questionsFile: QUESTIONS_FILE, recordingsDir: RECORDINGS_DIR, snapshotsDir: SNAPSHOTS_DIR });

/** A copy of the recordings, so a test can change one without touching the committed set. */
function copyRecordings(): string {
  const dir = mkdtempSync(join(tmpdir(), "eval-recordings-"));
  cpSync(RECORDINGS_DIR, dir, { recursive: true });
  return dir;
}

describe("replay of the committed seed set", () => {
  it("passes every answer and meets the committed baseline", () => {
    const result = committed();
    expect(result.problems).toEqual([]);
    expect(result.rows.filter((r) => !r.pass)).toEqual([]);
    expect(result.metrics.questions).toBeGreaterThanOrEqual(20);
    expect(checkAgainstBaseline(result.metrics, readBaseline(BASELINE_FILE))).toEqual([]);
  });

  it("labels the seed set as synthetic", () => {
    expect(committed().metrics.synthetic).toBe(true);
  });
});

describe("the gate", () => {
  it("fails when a recording is tampered with: an answer that names an unknown dataset", () => {
    const dir = copyRecordings();
    const path = join(dir, "q01-wards-by-county.json");
    const rec = JSON.parse(readFileSync(path, "utf8")) as { lang: string; datasets: { wards: string } };
    rec.lang = rec.lang.replace(rec.datasets.wards, "ds_not_in_the_list");
    writeFileSync(path, JSON.stringify(rec, null, 2));

    const result = replay({ questionsFile: QUESTIONS_FILE, recordingsDir: dir, snapshotsDir: SNAPSHOTS_DIR });
    expect(result.rows.find((r) => r.id === "q01-wards-by-county")).toMatchObject({ pass: false, reason: "unknown_dataset" });
    const failures = checkAgainstBaseline(result.metrics, readBaseline(BASELINE_FILE));
    expect(failures.some((f) => f.startsWith("pass rate fell"))).toBe(true);
  });

  it("fails when the baseline is shrunk: the prompt has grown past it by more than 5%", () => {
    const baseline = readBaseline(BASELINE_FILE);
    const shrunk: Baseline = { ...baseline, fragment_tokens: Math.floor(baseline.fragment_tokens * 0.9) };
    const failures = checkAgainstBaseline(committed().metrics, shrunk);
    expect(failures.some((f) => f.startsWith("fragment_tokens grew"))).toBe(true);
  });

  it("fails when the fragment snapshot grows without the baseline being refreshed", () => {
    const snap = loadSnapshots(SNAPSHOTS_DIR);
    const grown = {
      ...snap,
      fragment: `${snap.fragment}${"Keep answers short and plain. ".repeat(60)}`,
    };
    const result = replay({
      questionsFile: QUESTIONS_FILE,
      recordingsDir: RECORDINGS_DIR,
      snapshotsDir: SNAPSHOTS_DIR,
      snapshots: grown,
    });
    const failures = checkAgainstBaseline(result.metrics, readBaseline(BASELINE_FILE));
    expect(failures.some((f) => f.startsWith("fragment_tokens grew"))).toBe(true);
    expect(failures.some((f) => f.startsWith("mean_input_tokens grew"))).toBe(true);
  });

  it("passes growth of exactly 5% or less", () => {
    const baseline = readBaseline(BASELINE_FILE);
    const current = { ...committed().metrics, fragment_tokens: Math.floor(baseline.fragment_tokens * 1.05) };
    expect(checkAgainstBaseline(current, baseline).some((f) => f.startsWith("fragment_tokens"))).toBe(false);
  });
});
