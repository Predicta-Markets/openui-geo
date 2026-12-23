// Writes docs/components.md from contract/components.schema.json and the example fixtures.
// `tsx scripts/gen-components-doc.ts` writes it; `--check` fails when the file differs.
// Both modes first validate every fixture (scripts/fixtures.ts) and fail on any problem.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { CONTRACT_FILE, checkFixtureDir, readFixtures, type Fixture } from "./fixtures";

export const COMPONENTS_DOC_PATH = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "docs", "components.md");

/* A JSON Schema node, as written in contract/components.schema.json. Only the keys used here. */
interface Schema {
  type?: string | string[];
  description?: string;
  enum?: unknown[];
  anyOf?: Schema[];
  items?: Schema | false;
  prefixItems?: Schema[];
  properties?: Record<string, Schema>;
  required?: string[];
  pattern?: string;
  minimum?: number;
  maximum?: number;
  exclusiveMinimum?: number;
  minLength?: number;
  maxLength?: number;
  minItems?: number;
  maxItems?: number;
  default?: unknown;
}

interface ContractComponent {
  name: string;
  description: string;
  props: Schema;
}

/** A short type name for a schema node: "string", "number or null", "one of …", "[number, number]". */
export function typeName(schema: Schema): string {
  if (schema.enum) return `one of ${schema.enum.map((v) => `\`${JSON.stringify(v)}\``).join(", ")}`;
  if (schema.anyOf) {
    const parts = [...new Set(schema.anyOf.map(typeName))];
    const nullable = parts.includes("null");
    const rest = parts.filter((p) => p !== "null");
    return [...rest, ...(nullable ? ["null"] : [])].join(" or ");
  }
  if (schema.prefixItems) return `[${schema.prefixItems.map(typeName).join(", ")}]`;
  if (Array.isArray(schema.type)) return schema.type.join(" or ");
  if (schema.type === "array") {
    return schema.items && schema.items !== false ? `array of ${typeName(schema.items)}` : "array";
  }
  return schema.type ?? "any";
}

/** Limits a reader needs to know, in plain words. */
export function constraints(schema: Schema): string[] {
  const out: string[] = [];
  if (schema.minimum !== undefined && schema.maximum !== undefined) out.push(`${schema.minimum} to ${schema.maximum}`);
  else if (schema.minimum !== undefined) out.push(`at least ${schema.minimum}`);
  else if (schema.maximum !== undefined) out.push(`at most ${schema.maximum}`);
  else if (schema.exclusiveMinimum !== undefined) out.push(`more than ${schema.exclusiveMinimum}`);
  if (schema.minLength !== undefined || schema.maxLength !== undefined) {
    out.push(`${lengthWords(schema.minLength, schema.maxLength, "characters")}`);
  }
  if (schema.minItems !== undefined || schema.maxItems !== undefined) {
    out.push(lengthWords(schema.minItems, schema.maxItems, "items"));
  }
  if (schema.pattern !== undefined) out.push(`pattern \`${schema.pattern}\``);
  if (schema.default !== undefined) out.push(`default \`${JSON.stringify(schema.default)}\``);
  return out;
}

function lengthWords(min: number | undefined, max: number | undefined, unit: string): string {
  const lo = min ?? 0;
  if (max === undefined) return `at least ${lo} ${unit}`;
  if (lo === max) return `exactly ${lo} ${unit}`;
  return `${lo} to ${max} ${unit}`;
}

/** A description as a sentence: ends with a full stop unless it already ends with punctuation. */
function sentence(text: string): string {
  const trimmed = text.trim();
  if (trimmed === "") return "";
  return /[.!?]$/.test(trimmed) ? trimmed : `${trimmed}.`;
}

/** One line of Markdown table cell text: no pipes, no line breaks. */
function cell(text: string): string {
  return text.replace(/\|/g, "\\|").replace(/\s*\n\s*/g, " ").trim();
}

function propsTable(component: ContractComponent): string {
  const props = component.props.properties ?? {};
  const required = new Set(component.props.required ?? []);
  const names = Object.keys(props).sort();
  if (names.length === 0) return "This component takes no props.\n";
  const rows = names.map((name) => {
    const schema = props[name] ?? {};
    const limits = constraints(schema).join("; ");
    return `| \`${name}\` | ${cell(typeName(schema))} | ${required.has(name) ? "yes" : "no"} | ${cell(limits)} | ${cell(sentence(schema.description ?? ""))} |`;
  });
  return ["| Prop | Type | Required | Limits | Notes |", "| --- | --- | --- | --- | --- |", ...rows, ""].join("\n");
}

/* One real render per component, in docs/design/examples. A component without one shows no image. */
const RENDERS: Record<string, string> = {
  ChangeLayer: "Kenya counties, 2026 against 2020. Dashed outlines and the Projected tag mark values that are not observed.",
  FeatureTable: "A county table from the same dataset the map draws, sorted by population.",
  GeoMap: "A map with one layer and its legend. The basemap is blank in this capture.",
  GeographyMatchReview: "A survey spreadsheet checked against the county boundaries: matches, and suggestions for the rest.",
  HexLayer: "Population of East African places summed per H3 cell, over county density.",
  LayerControl: "Layers on and off, with an opacity slider for each.",
  MapLegend: "A legend for the raster layer, with its units.",
  PointLayer: "East African populated places, sized by population.",
  RasterLayer: "A population grid for Kenya, one square kilometre per cell.",
  ScenarioCompare: "Low growth and high growth, 2030, with a draggable divider.",
  ScenarioControl: "Switch between the low, projected and high scenarios.",
  TimeSlider: "Step through 2020 to 2030. Years after 2020 are projected.",
  UncertaintyLayer: "The range around each projected value, drawn as hatching.",
  VectorLayer: "Population density for Kenya counties, in five classes.",
};

export function renderComponentsDoc(components: ContractComponent[], fixtures: Fixture[]): string {
  const byName = new Map(fixtures.map((f) => [f.name, f.source.trimEnd()]));
  const sections = [...components]
    .sort((a, b) => (a.name < b.name ? -1 : 1))
    .map((component) => {
      const example = byName.get(component.name);
      if (example === undefined) throw new Error(`no fixture for ${component.name}`);
      return [
        `## ${component.name}`,
        "",
        sentence(component.description),
        "",
        ...(RENDERS[component.name]
          ? [`![${component.name}: ${RENDERS[component.name]}](design/examples/component-${component.name}.png)`, "", `*${RENDERS[component.name]}*`, ""]
          : []),
        propsTable(component),
        "Example, from `examples/host-app/fixtures/" + component.name + ".oui`:",
        "",
        "```text",
        example,
        "```",
        "",
      ].join("\n");
    });
  return [
    "<!-- Generated by packages/openui-geo/scripts/gen-components-doc.ts. Do not edit by hand. -->",
    "<!-- Regenerate with: pnpm -C packages/openui-geo docs:gen -->",
    "",
    "# Components",
    "",
    "Every component the map library registers, with its props. The props come from",
    "[`contract/components.schema.json`](../packages/openui-geo/contract/components.schema.json), the public contract,",
    "and each example is a fixture that the test suite validates.",
    "",
    "The pictures are real renders of these components, made with the package against a running geo-server and real data:",
    "WorldPop 2020 population counts (CC BY 4.0), geoBoundaries Kenya counties (public domain) and Natural Earth populated places",
    "(public domain). The basemap tiles are left out so the data is easy to read. The projection values are illustrative: a",
    "synthetic growth rate applied to the 2020 observed counts, to show how projected values look.",
    "",
    ...sections,
  ].join("\n");
}

/** Returns an error message when `current` differs from the freshly built document. */
export function checkComponentsDoc(current: string | null, fresh: string): string | null {
  if (current === null) return "docs/components.md is missing. Run `pnpm -C packages/openui-geo docs:gen`.";
  if (current !== fresh)
    return "docs/components.md is out of date. Run `pnpm -C packages/openui-geo docs:gen` and commit it.";
  return null;
}

const entry = process.argv[1] ? fileURLToPath(import.meta.url) === process.argv[1] : false;
if (entry) {
  const problems = checkFixtureDir();
  if (problems.length > 0) {
    console.error("docs:check: example fixtures are invalid:");
    for (const problem of problems) console.error(`  ${problem}`);
    process.exit(1);
  }
  const contract = JSON.parse(readFileSync(CONTRACT_FILE, "utf8")) as { components: ContractComponent[] };
  const fresh = renderComponentsDoc(contract.components, readFixtures());
  if (process.argv.includes("--check")) {
    const current = existsSync(COMPONENTS_DOC_PATH) ? readFileSync(COMPONENTS_DOC_PATH, "utf8") : null;
    const problem = checkComponentsDoc(current, fresh);
    if (problem) {
      console.error(`docs:check: ${problem}`);
      process.exit(1);
    }
    console.log("docs:check: docs/components.md is up to date");
  } else {
    mkdirSync(dirname(COMPONENTS_DOC_PATH), { recursive: true });
    writeFileSync(COMPONENTS_DOC_PATH, fresh);
    console.log(`wrote ${COMPONENTS_DOC_PATH}`);
  }
}
