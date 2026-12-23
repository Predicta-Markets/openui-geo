// Turns every registered component schema into JSON Schema: the public contract.
// `tsx scripts/gen-contract.ts` writes it; `--check` fails when the file differs.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { z } from "zod";
import { geoComponents } from "../src/openui/index";

export const CONTRACT_PATH = join(
  dirname(fileURLToPath(import.meta.url)),
  "..",
  "contract",
  "components.schema.json",
);

function sortKeys(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(sortKeys);
  if (value && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value as Record<string, unknown>)
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([k, v]) => [k, sortKeys(v)]),
    );
  }
  return value;
}

export function buildContract(): string {
  const components = [...geoComponents]
    .sort((a, b) => (a.name < b.name ? -1 : 1))
    .map((c) => {
      const props = z.toJSONSchema(c.props as unknown as z.ZodType, {
        unrepresentable: "any",
        io: "input",
      }) as { properties?: Record<string, unknown> };
      return {
        name: c.name,
        description: c.description,
        // OpenUI Lang arguments are positional, in declaration order. sortKeys below puts the
        // properties in alphabetical order, so the order is kept here.
        args: Object.keys(props.properties ?? {}),
        props,
      };
    });
  return JSON.stringify(sortKeys({ components }), null, 2) + "\n";
}

/** Returns an error message when `current` differs from the freshly built contract. */
export function checkContract(current: string | null, fresh: string): string | null {
  if (current === null) return "contract/components.schema.json is missing. Run `pnpm schema:gen`.";
  if (current !== fresh)
    return "contract/components.schema.json is out of date. Run `pnpm schema:gen` and commit it (with a changeset).";
  return null;
}

const entry = process.argv[1] ? fileURLToPath(import.meta.url) === process.argv[1] : false;
if (entry) {
  const fresh = buildContract();
  if (process.argv.includes("--check")) {
    const current = existsSync(CONTRACT_PATH) ? readFileSync(CONTRACT_PATH, "utf8") : null;
    const problem = checkContract(current, fresh);
    if (problem) {
      console.error(`schema:check: ${problem}`);
      process.exit(1);
    }
    console.log("schema:check: contract is up to date");
  } else {
    mkdirSync(dirname(CONTRACT_PATH), { recursive: true });
    writeFileSync(CONTRACT_PATH, fresh);
    console.log(`wrote ${CONTRACT_PATH}`);
  }
}
