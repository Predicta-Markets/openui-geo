import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { buildContract, checkContract, CONTRACT_PATH } from "../scripts/gen-contract";

describe("contract", () => {
  it("is stable and sorted", () => {
    const a = buildContract();
    expect(buildContract()).toBe(a);
    expect(a.endsWith("\n")).toBe(true);
    const parsed = JSON.parse(a) as { components: { name: string }[] };
    const names = parsed.components.map((c) => c.name);
    expect(names).toEqual([...names].sort());
    expect(names).toContain("GeoMap");
    expect(a).not.toContain("GeoChildPlaceholder");
  });

  it("matches the committed snapshot", () => {
    expect(checkContract(readFileSync(CONTRACT_PATH, "utf8"), buildContract())).toBeNull();
  });

  it("reports drift on a changed schema and on a missing file", () => {
    const fresh = buildContract();
    const mutated = fresh.replace('"maximum": 22', '"maximum": 23');
    expect(mutated).not.toBe(fresh);
    expect(checkContract(mutated, fresh)).toMatch(/out of date/);
    expect(checkContract(null, fresh)).toMatch(/missing/);
  });

  it("lists each component's props in positional order, not alphabetical", () => {
    const parsed = JSON.parse(buildContract()) as {
      components: { name: string; args: string[]; props: { properties: Record<string, unknown> } }[];
    };
    const geoMap = parsed.components.find((c) => c.name === "GeoMap");
    // OpenUI Lang calls are positional: GeoMap([lng, lat], zoom, "light", [layers]).
    expect(geoMap?.args).toEqual(["center", "zoom", "basemap", "children"]);
    for (const c of parsed.components) {
      expect([...c.args].sort()).toEqual(Object.keys(c.props.properties).sort());
    }
  });
});
