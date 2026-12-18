// The canned answers: one OpenUI Lang fixture per component and one full M1 answer. Fixtures name
// datasets with `{{dataset:<name>}}` tokens. The IDs come from fixtures/datasets.json (written by
// scripts/seed.sh, local to each machine) or, for a name it does not have, fixtures/datasets.example.json.

const fixtureText = import.meta.glob("../fixtures/*.openui", { eager: true, query: "?raw", import: "default" }) as Record<
  string,
  string
>;
const localDatasets = import.meta.glob("../fixtures/datasets.json", { eager: true, import: "default" }) as Record<
  string,
  Record<string, string>
>;
const exampleDatasets = import.meta.glob("../fixtures/datasets.example.json", { eager: true, import: "default" }) as Record<
  string,
  Record<string, string>
>;

export interface FixtureInfo {
  /** The file name without `.openui`. */
  id: string;
  /** Picker label, sentence case. */
  title: string;
  /** The user's message the answer replies to. */
  prompt: string;
  /** The root component: GeoMap, or GeographyMatchReview for the one fixture that stands alone. */
  root: "GeoMap" | "GeographyMatchReview";
  /** Mockup in docs/design/mockups that the fixture is meant to match, or null. */
  mockup: string | null;
}

/** Mockup mapping (OUG-14). Each fixture points at the mockup it should look like. */
const MOCKUPS = {
  "m1-answer": "map-answer-in-chat.png",
  "geography-match-review": "unmatched-place-names.png",
} as Record<string, string>;

const DEFAULT_MOCKUP = "component-sheet.png";

const FIXTURE_LIST: Omit<FixtureInfo, "mockup">[] = [
  { id: "m1-answer", title: "M1: map, points and legend", prompt: "Show stages and parent areas on a map, with a legend.", root: "GeoMap" },
  { id: "geomap", title: "GeoMap", prompt: "Show me the map.", root: "GeoMap" },
  { id: "vectorlayer", title: "VectorLayer", prompt: "Colour the wards by parent area.", root: "GeoMap" },
  { id: "rasterlayer", title: "RasterLayer", prompt: "Show rainfall as a raster.", root: "GeoMap" },
  { id: "pointlayer", title: "PointLayer", prompt: "Show each stage as a point, sized by registrations.", root: "GeoMap" },
  { id: "maplegend", title: "MapLegend", prompt: "Add a legend for the wards.", root: "GeoMap" },
  { id: "layercontrol", title: "LayerControl", prompt: "Let me show and hide the layers.", root: "GeoMap" },
  {
    id: "geography-match-review",
    title: "GeographyMatchReview",
    prompt: "Review the ward names that did not match.",
    root: "GeographyMatchReview",
  },
];

export const FIXTURES: FixtureInfo[] = FIXTURE_LIST.map((f) => ({
  ...f,
  mockup: MOCKUPS[f.id] ?? DEFAULT_MOCKUP,
}));

/** The dataset IDs for every token: the local file wins, the committed example fills the gaps. */
export function datasetIds(): Record<string, string> {
  const local = Object.values(localDatasets)[0] ?? {};
  const example = Object.values(exampleDatasets)[0] ?? {};
  return { ...example, ...local };
}

/** Replaces every `{{dataset:name}}` token. A token with no ID is an error, never an empty string. */
export function resolveTokens(text: string, datasets: Record<string, string>): string {
  const resolved = text.replace(/\{\{dataset:([a-z0-9_]+)\}\}/g, (_match, name: string) => {
    const id = datasets[name];
    if (!id) {
      throw new Error(`No dataset ID for "${name}". Run scripts/seed.sh, or add it to fixtures/datasets.example.json.`);
    }
    return id;
  });
  if (resolved.includes("{{")) throw new Error("A dataset token is malformed. Use {{dataset:name}}.");
  return resolved;
}

/** The fixture's source, with tokens resolved, as one string per line (the streaming unit). */
export function fixtureLines(id: string, datasets: Record<string, string> = datasetIds()): string[] {
  const file = Object.keys(fixtureText).find((path) => path.endsWith(`/${id}.openui`));
  if (!file) throw new Error(`No fixture named ${id}`);
  return resolveTokens(fixtureText[file]!, datasets).split("\n").filter((line) => line.trim() !== "");
}

/** Every fixture file on disk, by ID (for tests that check each one). */
export function fixtureIdsOnDisk(): string[] {
  return Object.keys(fixtureText).map((path) => path.replace(/^.*\//, "").replace(/\.openui$/, ""));
}

export function fixtureById(id: string): FixtureInfo {
  const f = FIXTURES.find((x) => x.id === id);
  if (!f) throw new Error(`Unknown fixture ${id}`);
  return f;
}
