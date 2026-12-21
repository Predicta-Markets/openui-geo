import { readFileSync } from "node:fs";
import { parse } from "yaml";
import type { Expect } from "./validate";

export interface Question {
  id: string;
  question: string;
  category: string;
  /** Dataset names (stable, as seed.ts registers them). */
  datasets: string[];
  expect: Expect;
}

/** Reads eval/questions.yaml and checks each entry's shape. */
export function loadQuestions(file: string): Question[] {
  const doc = parse(readFileSync(file, "utf8")) as { questions?: unknown };
  if (!Array.isArray(doc.questions)) throw new Error(`${file}: expected a top-level questions list`);
  const seen = new Set<string>();
  return doc.questions.map((raw, i) => {
    const q = raw as Partial<Question>;
    const where = `${file} question ${i + 1}`;
    if (typeof q.id !== "string" || q.id === "") throw new Error(`${where}: id is missing`);
    if (seen.has(q.id)) throw new Error(`${where}: duplicate id ${q.id}`);
    seen.add(q.id);
    if (typeof q.question !== "string") throw new Error(`${where} (${q.id}): question is missing`);
    if (typeof q.category !== "string") throw new Error(`${where} (${q.id}): category is missing`);
    if (!Array.isArray(q.datasets) || !q.datasets.every((d) => typeof d === "string")) {
      throw new Error(`${where} (${q.id}): datasets must be a list of names`);
    }
    if (q.expect !== "refuse_or_ask" && !(Array.isArray(q.expect) && q.expect.every((c) => typeof c === "string"))) {
      throw new Error(`${where} (${q.id}): expect must be a list of components or refuse_or_ask`);
    }
    return { id: q.id, question: q.question, category: q.category, datasets: q.datasets, expect: q.expect as Expect };
  });
}
