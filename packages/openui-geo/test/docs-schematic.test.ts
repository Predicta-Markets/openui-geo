import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";
import { checkFixtures } from "../scripts/fixtures";

// The home page of the docs site shows two answers in OpenUI Lang. They must be answers a host could render.
const schematic = join(dirname(fileURLToPath(import.meta.url)), "../../../apps/docs/components/system-diagram.tsx");

it("the answers on the docs home page are valid", () => {
  const source = readFileSync(schematic, "utf8");
  const answers = [...source.matchAll(/code: \[([\s\S]*?)\n {4}\],/g)].map((block, i) => ({
    name: `answer ${i + 1}`,
    source: [...block[1]!.matchAll(/'(.*)',/g)].map((line) => line[1]).join("\n"),
  }));
  expect(answers).toHaveLength(2);
  expect(checkFixtures(answers, [])).toEqual([]);
});
