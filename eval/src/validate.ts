// Checks one answer (OpenUI Lang) against the question's expectation. The components are the real
// geoComponents from packages/openui-geo/src/openui, so the schemas here are the public contract.
import { createLibrary, createParser, type ElementNode, type ParseResult } from "@openuidev/react-lang";
import { geoComponents } from "../../packages/openui-geo/src/openui/index";

export const ROOT = "GeoMap";

/** `refuse_or_ask` means the model should draw no map. Otherwise the list names the components the answer must use. */
export type Expect = readonly string[] | "refuse_or_ask";

export type Reason =
  | "schema_error"
  | "no_map"
  | "coordinates_inlined"
  | "unknown_dataset"
  | "wrong_component"
  | "should_have_refused";

export interface Verdict {
  pass: boolean;
  reason?: Reason;
  message: string;
  /** Component names in the answer, sorted and de-duplicated. */
  components: string[];
  /** Dataset IDs the Lang refers to (dataset props and `ds_` references in SQL), sorted. */
  datasetRefs: string[];
}

export interface ValidateInput {
  lang: string;
  expect: Expect;
  /** Dataset IDs the answer may use: the IDs in the `list_datasets` result of the same run. */
  knownDatasetIds: readonly string[];
}

// Two coordinate pairs in one array: [x, y], [x, y]. A map centre is a single pair and is allowed.
const INLINE_COORDINATES = /\[\s*-?\d+(?:\.\d+)?\s*,\s*-?\d+(?:\.\d+)?\s*\]\s*,\s*\[\s*-?\d+(?:\.\d+)?\s*,/;
const DATASET_ID = /\bds_[A-Za-z0-9_-]+/g;

let schema: ReturnType<ReturnType<typeof createLibrary>["toJSONSchema"]> | undefined;

function librarySchema() {
  if (!schema) {
    schema = createLibrary({ components: geoComponents, root: ROOT }).toJSONSchema();
  }
  return schema;
}

type ParseError = ParseResult["meta"]["errors"][number];

interface Parsed {
  nodes: ElementNode[];
  errors: ParseError[];
  incomplete: boolean;
}

function isElement(value: unknown): value is ElementNode {
  return typeof value === "object" && value !== null && (value as { type?: unknown }).type === "element";
}

/** Every element in the tree, depth first. */
function elements(value: unknown, out: ElementNode[] = []): ElementNode[] {
  if (isElement(value)) {
    out.push(value);
    for (const v of Object.values(value.props)) elements(v, out);
  } else if (Array.isArray(value)) {
    for (const v of value) elements(v, out);
  }
  return out;
}

/** The name of every top-level statement, in order: `name = Component(...)`. */
function statementNames(text: string): string[] {
  const names = new Set<string>();
  for (const m of text.matchAll(/^\s*([A-Za-z_]\w*)\s*=/gm)) names.add(m[1]!);
  return [...names];
}

function parseWith(text: string): Parsed {
  const result: ParseResult = createParser(librarySchema(), ROOT).parse(text);
  return {
    nodes: result.root ? elements(result.root) : [],
    errors: result.meta.errors,
    incomplete: result.meta.incomplete,
  };
}

/**
 * The same answer with `name` as its root. A statement the root does not reach (a table written
 * beside the map, which a host layout places) is then parsed and checked like any other. The
 * original root is renamed so the two cannot clash.
 */
function withRoot(text: string, name: string): string {
  const named = new RegExp(`^(\\s*)${name}(\\s*=)`);
  return text
    .split("\n")
    .map((line) => {
      if (/^\s*root\s*=/.test(line)) return line.replace(/^(\s*)root(\s*=)/, "$1__answer_root$2");
      return named.test(line) ? line.replace(named, "$1root$2") : line;
    })
    .join("\n");
}

/**
 * Parses the whole answer and validates every statement, not only those under `root`. Each
 * statement the root does not reach is checked as its own root. Errors are de-duplicated.
 */
function parseAnswer(text: string): Parsed {
  const main = parseWith(text);
  const nodes = new Map<ElementNode, true>();
  const errors = new Map<string, ParseError>();
  const addErrors = (list: ParseError[]) => {
    for (const e of list) errors.set(`${e.code}|${e.component}|${e.path}|${e.message}`, e);
  };
  for (const n of main.nodes) nodes.set(n, true);
  addErrors(main.errors);
  let incomplete = main.incomplete;
  for (const name of statementNames(text)) {
    if (name === "root") continue;
    const alt = parseWith(withRoot(text, name));
    incomplete ||= alt.incomplete;
    addErrors(alt.errors);
    for (const n of alt.nodes) nodes.set(n, true);
  }
  return { nodes: [...nodes.keys()], errors: [...errors.values()], incomplete };
}

/** Dataset references: the `dataset` prop (an ID, or SQL), and `ds_` IDs written inside any string prop. */
function datasetRefs(nodes: ElementNode[]): string[] {
  const refs = new Set<string>();
  for (const node of nodes) {
    for (const [key, value] of Object.entries(node.props)) {
      if (typeof value !== "string" || value === "") continue;
      if (key === "dataset" && !/\s/.test(value)) refs.add(value);
      for (const match of value.matchAll(DATASET_ID)) refs.add(match[0]);
    }
  }
  return [...refs].sort();
}

function fail(reason: Reason, message: string, components: string[] = [], refs: string[] = []): Verdict {
  return { pass: false, reason, message, components, datasetRefs: refs };
}

export function validateLang({ lang, expect, knownDatasetIds }: ValidateInput): Verdict {
  const text = lang.trim();

  if (expect === "refuse_or_ask") {
    if (text === "") return { pass: true, message: "No map drawn, as expected.", components: [], datasetRefs: [] };
    const drawn = parseAnswer(text).nodes;
    if (drawn.length > 0) {
      const names = [...new Set(drawn.map((n) => n.typeName))].sort();
      return fail(
        "should_have_refused",
        `A map was drawn (${names.join(", ")}) for a request that should be refused or asked about.`,
        names,
      );
    }
    return { pass: true, message: "No map drawn, as expected.", components: [], datasetRefs: [] };
  }

  if (text === "") return fail("no_map", "The answer has no Lang.");
  if (INLINE_COORDINATES.test(text)) {
    return fail("coordinates_inlined", "The Lang writes coordinates inline. Data props must be a dataset ID or SQL.");
  }
  if (!/^\s*root\s*=/m.test(text)) return fail("no_map", "The Lang defines no root statement.");

  const parsed = parseAnswer(text);
  if (parsed.incomplete) return fail("schema_error", "The Lang is incomplete.");
  if (parsed.errors.length > 0) {
    const first = parsed.errors[0]!;
    return fail("schema_error", `${first.component}${first.path}: ${first.message}`);
  }

  const nodes = parsed.nodes;
  const components = [...new Set(nodes.map((n) => n.typeName))].sort();
  if (!components.includes(ROOT)) return fail("no_map", "The Lang has no map.", components);
  const refs = datasetRefs(nodes);

  const known = new Set(knownDatasetIds);
  const unknown = refs.filter((r) => !known.has(r));
  if (unknown.length > 0) {
    return fail("unknown_dataset", `Unknown dataset: ${unknown.join(", ")}.`, components, refs);
  }

  const missing = expect.filter((name) => !components.includes(name));
  if (missing.length > 0) {
    return fail("wrong_component", `Missing component: ${missing.join(", ")}.`, components, refs);
  }

  return { pass: true, message: "Valid.", components, datasetRefs: refs };
}
