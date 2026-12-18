import { describe, expect, it } from "vitest";
import { computeStack, type StackEntry } from "./layer-stack";

const m = (id: string, seq: number, extra: Partial<StackEntry> = {}): StackEntry => ({ id, kind: "maplibre", seq, ...extra });
const d = (id: string, seq: number, extra: Partial<StackEntry> = {}): StackEntry => ({ id, kind: "deck", seq, ...extra });
const ids = (s: { id: string }[]) => s.map((x) => x.id);

describe("computeStack order", () => {
  it("draws in child order, first at the bottom", () => {
    const stack = computeStack([m("a", 0), d("b", 1), m("c", 2)]);
    expect(ids(stack)).toEqual(["a", "b", "c"]);
    expect(stack.map((s) => s.beforeId)).toEqual(["c", "c", undefined]);
  });

  it("moves an entry to its order position", () => {
    const stack = computeStack([m("a", 0, { order: 5 }), m("b", 1)]);
    expect(ids(stack)).toEqual(["b", "a"]);
  });

  it("breaks an order tie by child order", () => {
    const stack = computeStack([m("a", 0, { order: 1 }), m("b", 1, { order: 1 })]);
    expect(ids(stack)).toEqual(["a", "b"]);
  });
});

describe("computeStack beforeLabels", () => {
  it("puts beforeLabels entries in the lower band, under every other entry", () => {
    const stack = computeStack([m("upper", 0), m("low", 1, { beforeLabels: true })], "labels");
    expect(ids(stack)).toEqual(["low", "upper"]);
    expect(stack.map((s) => s.beforeLabels)).toEqual([true, false]);
  });

  it("draws the topmost lower entry under the basemap labels", () => {
    const stack = computeStack([m("low", 0, { beforeLabels: true }), m("upper", 1)], "labels");
    expect(stack[0]!.beforeId).toBe("labels");
    expect(stack[1]!.beforeId).toBeUndefined();
  });

  it("keeps a lower entry under the next lower MapLibre entry, not the labels", () => {
    const stack = computeStack(
      [m("low1", 0, { beforeLabels: true }), m("low2", 1, { beforeLabels: true }), m("upper", 2)],
      "labels",
    );
    expect(stack.find((s) => s.id === "low1")!.beforeId).toBe("low2");
    expect(stack.find((s) => s.id === "low2")!.beforeId).toBe("labels");
  });

  it("leaves the topmost lower entry without a beforeId when there are no labels", () => {
    const stack = computeStack([m("low", 0, { beforeLabels: true }), m("upper", 1)]);
    expect(stack[0]).toMatchObject({ id: "low", beforeLabels: true, beforeId: undefined });
  });

  it("does not let an order lift a lower entry above an upper one", () => {
    const stack = computeStack([m("low", 0, { beforeLabels: true, order: 100 }), m("upper", 1, { order: -100 })], "labels");
    expect(ids(stack)).toEqual(["low", "upper"]);
  });

  it("keeps an upper entry with a low order below no lower entry", () => {
    const stack = computeStack([m("upper", 0, { order: -5 }), m("low", 1, { beforeLabels: true })], "labels");
    expect(ids(stack)).toEqual(["low", "upper"]);
  });
});
