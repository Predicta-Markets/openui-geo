// The docs' OpenUI Lang examples (examples/host-app/fixtures) must stay valid against the
// components. The same check runs in docs:check, so a drifting fixture fails in CI.
import { describe, expect, it } from "vitest";
import {
  checkFixtureDir,
  checkFixtures,
  contractComponentNames,
  readFixtures,
  type Fixture,
} from "../../scripts/fixtures";

const layer = (id: string, dataset: string, scale: string, breaks: string) =>
  `${id} = VectorLayer("${id}", "${dataset}", "change_pct", "${scale}", ${breaks})`;

/** One invalid program, checked alone against no required components. */
function errorsOf(source: string): string[] {
  const fixture: Fixture = { name: "case", source };
  return checkFixtures([fixture], []);
}

describe("doc fixtures", () => {
  it("every fixture is valid and every contract component has one", () => {
    expect(checkFixtureDir()).toEqual([]);
  });

  it("the fixture set covers the contract, one file per component", () => {
    const names = readFixtures().map((f) => f.name);
    expect(names).toEqual(contractComponentNames());
  });

  it("reports a value that is not a dataset ID", () => {
    expect(errorsOf(`${layer("wards", "ds_wards", "diverging", "[-5, 0, 10]")}\n` +
      `root = GeoMap([0, 20], 3, "light", [wards])`)).toEqual([]);
    const coordinates = `wards = VectorLayer("wards", [36.8, -1.3], "change_pct", "diverging", [-5, 0, 10])\n` +
      `root = GeoMap([0, 20], 3, "light", [wards])`;
    expect(errorsOf(coordinates).length).toBeGreaterThan(0);
  });

  it("rejects a colour scale that does not exist", () => {
    const rainbow = `${layer("wards", "ds_wards", "rainbow", "[-5, 0, 10]")}\n` +
      `root = GeoMap([0, 20], 3, "light", [wards])`;
    expect(errorsOf(rainbow).length).toBeGreaterThan(0);
  });

  it("rejects a component the library does not know", () => {
    const unknown = `t = Table("x")\nroot = GeoMap([0, 20], 3, "light", [t])`;
    expect(errorsOf(unknown).length).toBeGreaterThan(0);
  });

  it("rejects a required prop that is missing", () => {
    expect(errorsOf(`root = GeographyMatchReview()`).length).toBeGreaterThan(0);
  });

  it("rejects more layers in one map than the map holds", () => {
    const layers = Array.from({ length: 9 }, (_, i) => `l${i} = RasterLayer("r${i}", "ds_rainfall", "blues", [0, 100])`);
    const ids = Array.from({ length: 9 }, (_, i) => `l${i}`).join(", ");
    expect(errorsOf(`${layers.join("\n")}\nroot = GeoMap([0, 20], 3, "light", [${ids}])`).length).toBeGreaterThan(0);
  });

  it("reports a contract component that has no fixture", () => {
    const fixtures = readFixtures().filter((f) => f.name !== "TimeSlider");
    const errors = checkFixtures(fixtures, contractComponentNames());
    expect(errors).toContain("TimeSlider has no fixture in examples/host-app/fixtures");
  });
});
