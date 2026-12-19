import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { GeoError } from "./errors";
import { NO_MATCH, periodExpression } from "./filter";
import { buildVectorBundle, tooltip, type VectorLayerProps } from "./VectorLayer";
import type { TileJson } from "./tilejson";
import { CATEGORICAL } from "./palette";

const fixture = JSON.parse(
  readFileSync(join(__dirname, "../../../../testdata/tilejson/wards_change.json"), "utf8"),
) as TileJson;

const base: VectorLayerProps = {
  id: "change",
  dataset: "ds_wards",
  colorBy: "change_pct",
  scale: "diverging",
  breaks: [-5, 0, 10],
};

describe("buildVectorBundle", () => {
  it("builds one vector source and three layers: fill, outline and highlight", () => {
    const b = buildVectorBundle(base, fixture, false);
    expect(Object.keys(b.sources)).toEqual(["change"]);
    expect(b.layers.map((l) => l.id)).toEqual(["change-fill", "change-line", "change-highlight"]);
    for (const l of b.layers) {
      expect(l).toMatchObject({ source: "change", "source-layer": "wards" });
    }
  });

  it("gives the source the server's tile URLs unchanged", () => {
    const b = buildVectorBundle(base, fixture, false);
    expect(b.sources.change!.tiles).toEqual(fixture.tiles);
  });

  it("colours the fill by the column, with a guard for missing values", () => {
    const fill = buildVectorBundle(base, fixture, false).layers[0] as { paint: Record<string, unknown> };
    expect(JSON.stringify(fill.paint["fill-color"])).toContain('"change_pct"');
    expect(JSON.stringify(fill.paint["fill-color"])).toContain('"typeof"');
  });

  it("draws a dashed outline for projected data and a plain one otherwise", () => {
    const observed = buildVectorBundle(base, fixture, false).layers[1] as { paint: Record<string, unknown> };
    const projected = buildVectorBundle(base, fixture, true).layers[1] as { paint: Record<string, unknown> };
    expect(observed.paint["line-dasharray"]).toBeUndefined();
    expect(projected.paint["line-dasharray"]).toEqual([2, 2]);
  });

  it("applies the filter to the fill and the outline, and not to the highlight", () => {
    const b = buildVectorBundle({ ...base, filter: { column: "pop", op: "gt", value: 100 } }, fixture, false);
    const condition = [">", ["get", "pop"], 100];
    expect((b.layers[0] as { filter?: unknown }).filter).toEqual(condition);
    expect((b.layers[1] as { filter?: unknown }).filter).toEqual(condition);
    expect((b.layers[2] as { filter?: unknown }).filter).toEqual(NO_MATCH);
  });

  it("refuses a colorBy column the tiles do not carry, naming it and the tile columns", () => {
    const err = (() => {
      try {
        buildVectorBundle({ ...base, colorBy: "ghost" }, fixture, false);
      } catch (e) {
        return e;
      }
    })();
    expect(err).toBeInstanceOf(GeoError);
    expect(err).toMatchObject({ code: "invalid_props" });
    expect((err as GeoError).message).toContain('"ghost"');
    expect((err as GeoError).message).toContain("pcode, ward_name, change_pct, pop");
  });

  it("refuses a label or filter column the tiles do not carry", () => {
    expect(() => buildVectorBundle({ ...base, label: "ghost" }, fixture, false)).toThrow(/"ghost"/);
    expect(() =>
      buildVectorBundle({ ...base, filter: { column: "ghost", op: "eq", value: 1 } }, fixture, false),
    ).toThrow(/"ghost"/);
  });

  it("refuses tiles with no pcode, because the highlight needs it", () => {
    const noPcode: TileJson = {
      ...fixture,
      vector_layers: [{ id: "wards", fields: { change_pct: "Number" } }],
    };
    expect(() => buildVectorBundle(base, noPcode, false)).toThrow(/"pcode"/);
  });

  it("builds a categorical scale from the categories, with no breaks", () => {
    const b = buildVectorBundle(
      { id: "land", dataset: "ds_wards", colorBy: "ward_name", scale: "categorical", categories: ["Farmland", "Water"] },
      fixture,
      false,
    );
    expect(b.scale).toMatchObject({ kind: "categorical", categories: ["Farmland", "Water"], colors: CATEGORICAL.slice(0, 2) });
  });

  it("reports an invalid scale as invalid_props", () => {
    expect(() => buildVectorBundle({ ...base, breaks: [5, 1] }, fixture, false)).toThrow(/ascending/);
  });
});

describe("buildVectorBundle with a period", () => {
  const period = { field: "period", value: "2020" };
  const periodTiles: TileJson = {
    ...fixture,
    vector_layers: [{ id: "wards", fields: { ...fixture.vector_layers?.[0]?.fields, period: "String" } }],
  };

  it("filters the fill and outline by the period alone when the model sets no filter", () => {
    const b = buildVectorBundle(base, periodTiles, false, period);
    expect((b.layers[0] as { filter?: unknown }).filter).toEqual(periodExpression("period", "2020"));
    expect((b.layers[1] as { filter?: unknown }).filter).toEqual(periodExpression("period", "2020"));
  });

  it("joins the period with the model's filter, and keeps both", () => {
    const b = buildVectorBundle({ ...base, filter: { column: "pop", op: "gt", value: 100 } }, periodTiles, false, period);
    expect((b.layers[0] as { filter?: unknown }).filter).toEqual([
      "all",
      periodExpression("period", "2020"),
      [">", ["get", "pop"], 100],
    ]);
  });

  it("filters the highlight by the period too, so a hidden area cannot show a highlight", () => {
    const b = buildVectorBundle(base, periodTiles, false, period);
    expect((b.layers[2] as { filter?: unknown }).filter).toEqual(["all", periodExpression("period", "2020"), NO_MATCH]);
  });

  it("leaves the layers unfiltered when no period is set", () => {
    const b = buildVectorBundle(base, periodTiles, false);
    expect((b.layers[0] as { filter?: unknown }).filter).toBeUndefined();
  });

  it("refuses tiles with no period column, naming it", () => {
    expect(() => buildVectorBundle(base, fixture, false, period)).toThrow(/"period"/);
  });
});

describe("tooltip", () => {
  it("shows the label and the value as text, never as HTML", () => {
    const scale = buildVectorBundle(base, fixture, false).scale;
    const el = tooltip("<img src=x onerror=alert(1)>", 12.5, scale);
    expect(el.querySelector("img")).toBeNull();
    expect(el.textContent).toContain("<img src=x onerror=alert(1)>");
    expect(el.textContent).toContain("+12.5");
  });
});

describe("buildVectorBundle with a scenario filter", () => {
  const scenarioTiles: TileJson = {
    ...fixture,
    vector_layers: [{ id: "wards", fields: { pcode: "string", change_pct: "number", scenario: "string", period: "number" } }],
  };
  const extra = { expression: ["all", ["==", ["get", "scenario"], "low"]], columns: ["scenario"] };

  it("holds the period, the layer filter and the scenario filter together", () => {
    const b = buildVectorBundle(
      { ...base, filter: { column: "change_pct", op: "gt", value: 0 }, extraFilter: extra },
      scenarioTiles,
      true,
      { field: "period", value: "2030" },
    );
    const fill = b.layers.find((l) => l.id === "change-fill") as { filter?: unknown };
    expect(fill.filter).toEqual([
      "all",
      periodExpression("period", "2030"),
      ["all", [">", ["get", "change_pct"], 0], ["all", ["==", ["get", "scenario"], "low"]]],
    ]);
  });

  it("draws the fill and outline with both the layer filter and the scenario filter", () => {
    const b = buildVectorBundle({ ...base, filter: { column: "change_pct", op: "gt", value: 0 }, extraFilter: extra }, scenarioTiles, true);
    const fill = b.layers.find((l) => l.id === "change-fill") as { filter?: unknown };
    expect(fill.filter).toEqual(["all", [">", ["get", "change_pct"], 0], ["all", ["==", ["get", "scenario"], "low"]]]);
    const line = b.layers.find((l) => l.id === "change-line") as { filter?: unknown };
    expect(line.filter).toEqual(fill.filter);
    const highlight = b.layers.find((l) => l.id === "change-highlight") as { filter?: unknown };
    expect(highlight.filter).not.toEqual(fill.filter);
  });

  it("uses the scenario filter alone when the layer has no filter of its own", () => {
    const b = buildVectorBundle({ ...base, extraFilter: extra }, scenarioTiles, false);
    expect(b.layers.find((l) => l.id === "change-fill")).toMatchObject({ filter: ["all", ["==", ["get", "scenario"], "low"]] });
  });

  it("reports invalid_props when the tiles lack a scenario column", () => {
    expect(() => buildVectorBundle({ ...base, extraFilter: extra }, fixture, true)).toThrow(GeoError);
    try {
      buildVectorBundle({ ...base, extraFilter: extra }, fixture, true);
    } catch (e) {
      expect((e as GeoError).code).toBe("invalid_props");
      expect((e as Error).message).toContain('"scenario"');
    }
  });
});
