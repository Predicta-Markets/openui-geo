// Checks every canned answer against the geo library, with no model, no network and no server.
import { createParser, type ElementNode } from "@openuidev/react-lang";
import { describe, expect, it } from "vitest";
import { geoLibrary } from "@predicta-markets/openui-geo/openui";
import { FIXTURES, fixtureById, fixtureIdsOnDisk, fixtureLines, resolveTokens } from "./fixtures";

const STREAM_NUMBERS_OK = new Set(["center", "breaks", "range", "radiusRange", "classes"]);

/** Every element in the parsed tree, depth first. */
function elements(node: unknown, out: ElementNode[] = []): ElementNode[] {
  if (Array.isArray(node)) node.forEach((n) => elements(n, out));
  else if (node && typeof node === "object") {
    const n = node as { type?: string; props?: Record<string, unknown> };
    if (n.type === "element") out.push(node as ElementNode);
    for (const v of Object.values(n)) if (v && typeof v === "object") elements(v, out);
  }
  return out;
}

/** The test's view of the datasets: stub IDs, so every token resolves without any file on disk. */
const datasets = { wards_sample: "ds_wards_sample", stages_sample: "ds_stages_sample", rainfall_sample: "ds_rainfall_sample", messy_wards_join: "ds_messy_wards_join" };

describe("canned fixtures", () => {
  const library = geoLibrary();
  const registered = new Set(Object.keys(library.components));

  it("has a manifest entry and a file for every fixture", () => {
    expect(fixtureIdsOnDisk().sort()).toEqual(FIXTURES.map((f) => f.id).sort());
  });

  it.each(FIXTURES.map((f) => [f.id]))("%s parses with no errors", (id) => {
    const fixture = fixtureById(id);
    const lib = geoLibrary({ root: fixture.root });
    const parser = createParser(lib.toJSONSchema(), fixture.root);
    const result = parser.parse(fixtureLines(id, datasets).join("\n"));
    expect(result.meta.errors).toEqual([]);
    expect(result.root).not.toBeNull();
  });

  it.each(FIXTURES.map((f) => [f.id]))("%s uses only registered components", (id) => {
    const text = fixtureLines(id, datasets).join("\n");
    const called = [...text.matchAll(/\b([A-Z][A-Za-z]+)\(/g)].map((m) => m[1]!);
    const names = new Set(called);
    for (const name of names) {
      expect(registered.has(name), `${name} is not registered`).toBe(true);
    }
    expect(names.size).toBeGreaterThan(0);
  });

  it.each(FIXTURES.map((f) => [f.id]))("%s passes no number arrays as data props", (id) => {
    const fixture = fixtureById(id);
    const parser = createParser(geoLibrary({ root: fixture.root }).toJSONSchema(), fixture.root);
    const result = parser.parse(fixtureLines(id, datasets).join("\n"));
    for (const el of elements(result.root)) {
      for (const [prop, value] of Object.entries(el.props ?? {})) {
        const isNumbers = Array.isArray(value) && value.length > 0 && value.every((v) => typeof v === "number");
        if (isNumbers && !STREAM_NUMBERS_OK.has(prop)) {
          throw new Error(`${el.typeName}.${prop} is a number array; data props take a dataset ID`);
        }
      }
    }
  });

  it.each(FIXTURES.map((f) => [f.id]))("%s ends with its root component once streamed", (id) => {
    const fixture = fixtureById(id);
    const lines = fixtureLines(id, datasets);
    const parser = createParser(geoLibrary({ root: fixture.root }).toJSONSchema(), fixture.root);
    const partial = parser.parse(lines.slice(0, -1).join("\n"));
    const full = parser.parse(lines.join("\n"));
    expect(full.root?.typeName).toBe(fixture.root);
    // Before the last line the root is not yet written, so the stream has nothing to end on.
    expect(partial.root?.typeName === fixture.root).toBe(false);
  });

  it("the M1 answer has a map, a vector layer, a point layer and a legend", () => {
    const names = new Set([...fixtureLines("m1-answer", datasets).join("\n").matchAll(/\b([A-Z][A-Za-z]+)\(/g)].map((m) => m[1]));
    expect([...names].sort()).toEqual(["GeoMap", "MapLegend", "PointLayer", "VectorLayer"]);
  });

  it("an unresolved dataset token is an error, not an empty string", () => {
    expect(() => resolveTokens(`p = PointLayer("p", "{{dataset:nope}}")`, {})).toThrow(/No dataset ID for "nope"/);
    expect(() => resolveTokens(`p = PointLayer("p", "{{dataset: x}}")`, {})).toThrow(/malformed/);
  });
});
