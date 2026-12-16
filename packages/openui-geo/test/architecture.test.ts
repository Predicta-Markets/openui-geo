import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const src = join(__dirname, "..", "src");

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    return statSync(p).isDirectory() ? files(p) : [p];
  });
}

// Matches static imports, re-exports, dynamic import() and require() of @openuidev/*.
const openuiImport =
  /(?:\bfrom\s*|\bimport\s*\(?\s*|\brequire\s*\(\s*)["']@openuidev\//;

describe("architecture", () => {
  it("src/core never imports @openuidev/*", () => {
    const offenders = files(join(src, "core")).filter((f) =>
      openuiImport.test(readFileSync(f, "utf8")),
    );
    expect(offenders).toEqual([]);
  });

  it("only src/openui imports @openuidev/*", () => {
    const offenders = files(src)
      .filter((f) => !f.endsWith(".test.ts") && !f.endsWith(".test.tsx"))
      .filter((f) => openuiImport.test(readFileSync(f, "utf8")))
      .filter((f) => !f.startsWith(join(src, "openui") + "/"));
    expect(offenders).toEqual([]);
  });

  it("src/index.ts re-exports openui only through ./openui", () => {
    const index = readFileSync(join(src, "index.ts"), "utf8");
    expect(openuiImport.test(index)).toBe(false);
  });

  it("the detector catches every import form", () => {
    for (const line of [
      `import { x } from "@openuidev/react-lang";`,
      `import "@openuidev/react-lang";`,
      `export * from '@openuidev/react-lang';`,
      `const m = await import("@openuidev/react-lang");`,
      `const m = require("@openuidev/react-lang");`,
    ]) {
      expect(openuiImport.test(line), line).toBe(true);
    }
  });
});
