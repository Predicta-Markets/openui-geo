// Headless validation of the OpenUI Lang fixtures in examples/host-app/fixtures.
// No render and no DOM: the parser from @openuidev/react-lang, then each element's props go
// through its component's Zod schema. Used by gen-components-doc.ts (docs:check) and by
// test/openui/doc-fixtures.test.tsx, so the examples in the docs cannot drift from the schemas.
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { createLibrary, createParser, type ElementNode } from "@openuidev/react-lang";
import { geoComponents } from "../src/openui/index";
import { checkChildren } from "../src/openui/children";

const here = dirname(fileURLToPath(import.meta.url));
export const FIXTURES_DIR = join(here, "..", "..", "..", "examples", "host-app", "fixtures");
export const CONTRACT_FILE = join(here, "..", "contract", "components.schema.json");

export interface Fixture {
  /** File name without `.oui`. */
  name: string;
  source: string;
}

/** Every `*.oui` file in `dir`, sorted by name. */
export function readFixtures(dir: string = FIXTURES_DIR): Fixture[] {
  return readdirSync(dir)
    .filter((file) => file.endsWith(".oui"))
    .sort()
    .map((file) => ({ name: file.slice(0, -".oui".length), source: readFileSync(join(dir, file), "utf8") }));
}

/** Component names in the public contract, sorted. */
export function contractComponentNames(file: string = CONTRACT_FILE): string[] {
  const contract = JSON.parse(readFileSync(file, "utf8")) as { components: { name: string }[] };
  return contract.components.map((c) => c.name).sort();
}

const library = createLibrary({ components: geoComponents, root: "GeoMap" });
const parser = createParser(library.toJSONSchema(), "GeoMap");
const schemaByName = new Map(geoComponents.map((c) => [c.name, c.props]));

/** Every element in the tree, depth first, including the ones nested in props. */
function elementsIn(node: unknown, out: ElementNode[] = []): ElementNode[] {
  if (Array.isArray(node)) {
    for (const item of node) elementsIn(item, out);
  } else if (node && typeof node === "object") {
    const value = node as Record<string, unknown>;
    if (value.type === "element") out.push(value as unknown as ElementNode);
    for (const child of Object.values(value)) elementsIn(child, out);
  }
  return out;
}

function holdsElement(value: unknown): boolean {
  if (Array.isArray(value)) return value.some(holdsElement);
  return !!value && typeof value === "object" && (value as { type?: unknown }).type === "element";
}

/** The props without the values that are (or hold) nested elements. */
function withoutNestedElements(props: Record<string, unknown>): Record<string, unknown> {
  return Object.fromEntries(Object.entries(props).filter(([, value]) => !holdsElement(value)));
}

/**
 * Validates fixtures and returns one message per problem (empty when all is well).
 * `requiredComponents`: every name here must appear in at least one fixture.
 */
export function checkFixtures(fixtures: Fixture[], requiredComponents: string[]): string[] {
  const errors: string[] = [];
  const covered = new Set<string>();

  for (const fixture of fixtures) {
    const result = parser.parse(fixture.source);
    for (const error of result.meta.errors) {
      if (error.severity === "warning") continue;
      errors.push(`${fixture.name}: ${error.component} ${error.path}: ${error.message}`);
    }
    if (!result.root) errors.push(`${fixture.name}: no root element`);
    for (const name of result.meta.unresolved) errors.push(`${fixture.name}: unresolved name ${name}`);
    if (result.meta.incomplete) errors.push(`${fixture.name}: input is incomplete`);

    for (const element of elementsIn(result.root)) {
      covered.add(element.typeName);
      const schema = schemaByName.get(element.typeName);
      if (!schema) {
        errors.push(`${fixture.name}: ${element.typeName} is not a geo component`);
        continue;
      }
      // Nested elements (a map's layers) are checked on their own in this loop, so their
      // props are left out of the parent's Zod pass. A GeoMap's children get the same check
      // GeoMap runs when it renders.
      const parsed = schema.safeParse(withoutNestedElements(element.props));
      if (!parsed.success) {
        for (const issue of parsed.error.issues) {
          const path = issue.path.length ? issue.path.join(".") : "(props)";
          errors.push(`${fixture.name}: ${element.typeName} ${path}: ${issue.message}`);
        }
      }
      if (element.typeName === "GeoMap") {
        for (const problem of checkChildren(element.props.children as unknown[] | undefined)) {
          errors.push(`${fixture.name}: GeoMap children: ${problem}`);
        }
      }
    }
  }

  for (const name of requiredComponents) {
    if (!covered.has(name)) errors.push(`${name} has no fixture in examples/host-app/fixtures`);
  }
  return errors;
}

/** The checks on the real fixtures and the real contract. */
export function checkFixtureDir(dir: string = FIXTURES_DIR, contract: string = CONTRACT_FILE): string[] {
  return checkFixtures(readFixtures(dir), contractComponentNames(contract));
}
