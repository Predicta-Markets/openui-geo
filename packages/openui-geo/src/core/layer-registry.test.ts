import { describe, expect, it, vi } from "vitest";
import { LayerRegistry } from "./layer-registry";

describe("LayerRegistry status", () => {
  it("publishes status changes, ignores identical reports and clears on unregister", () => {
    const r = new LayerRegistry();
    const fn = vi.fn();
    r.subscribe(fn);
    const off = r.register({ id: "a", kind: "deck", create: () => null });
    fn.mockClear();
    r.setStatus("a", { status: "loading" });
    const first = r.statuses();
    r.setStatus("a", { status: "loading" });
    expect(fn).toHaveBeenCalledTimes(1);
    expect(r.statuses()).toBe(first);
    r.setStatus("a", { status: "error", error: { code: "x", message: "m" } });
    expect(r.statuses().get("a")?.status).toBe("error");
    off();
    expect(r.statuses().has("a")).toBe(false);
  });

  it("invalidate notifies subscribers for a registered layer and keeps the stack snapshot", () => {
    const r = new LayerRegistry();
    r.register({ id: "a", kind: "deck", create: () => null });
    const stack = r.stack();
    const fn = vi.fn();
    r.subscribe(fn);
    r.invalidate("a");
    expect(fn).toHaveBeenCalledTimes(1);
    expect(r.stack()).toBe(stack);
    r.invalidate("missing");
    expect(fn).toHaveBeenCalledTimes(1);
  });
});

describe("LayerRegistry version and meta", () => {
  it("updates a layer's version and meta in place, keeping its place in the stack", () => {
    const r = new LayerRegistry();
    r.register({ id: "a", kind: "maplibre", create: () => null });
    r.register({ id: "b", kind: "maplibre", create: () => null });
    const ids = () => r.stack().map((s) => s.id);
    expect(ids()).toEqual(["a", "b"]);
    r.update("a", { version: "v2", meta: { scale: "sequential" } });
    expect(r.entry("a")).toEqual({ kind: "maplibre", version: "v2" });
    expect(ids()).toEqual(["a", "b"]);
    expect(r.metas().get("a")).toEqual({ scale: "sequential" });
  });

  it("notifies subscribers on meta change and clears meta when unregistered", () => {
    const r = new LayerRegistry();
    const fn = vi.fn();
    const off = r.register({ id: "a", kind: "deck", meta: { n: 1 }, create: () => null });
    r.subscribe(fn);
    r.update("a", { meta: { n: 2 } });
    expect(fn).toHaveBeenCalledTimes(1);
    expect(r.metas().get("a")).toEqual({ n: 2 });
    off();
    expect(r.metas().has("a")).toBe(false);
  });

  it("refresh notifies subscribers without changing the stack", () => {
    const r = new LayerRegistry();
    r.register({ id: "a", kind: "deck", create: () => null });
    const fn = vi.fn();
    r.subscribe(fn);
    r.refresh();
    expect(fn).toHaveBeenCalledTimes(1);
  });
});

describe("LayerRegistry stack place across re-registration", () => {
  it("keeps a layer's place when it is unregistered and registered again in one task", () => {
    const r = new LayerRegistry();
    const off = r.register({ id: "a", kind: "maplibre", create: () => null });
    r.register({ id: "b", kind: "maplibre", create: () => null });
    off();
    r.register({ id: "a", kind: "maplibre", create: () => null });
    expect(r.stack().map((s) => s.id)).toEqual(["a", "b"]);
  });

  it("puts a layer added again in a later task on top", async () => {
    const r = new LayerRegistry();
    const off = r.register({ id: "a", kind: "maplibre", create: () => null });
    r.register({ id: "b", kind: "maplibre", create: () => null });
    off();
    await Promise.resolve();
    r.register({ id: "a", kind: "maplibre", create: () => null });
    expect(r.stack().map((s) => s.id)).toEqual(["b", "a"]);
  });
});

describe("LayerRegistry shared props and overrides", () => {
  it("reports the effective state: schema props, overridden by the user", () => {
    const r = new LayerRegistry();
    r.register({ id: "a", kind: "maplibre", style: { visible: false, opacity: 0.5, minZoom: 2 }, create: () => null });
    expect(r.effective("a")).toEqual({ visible: false, opacity: 0.5, minZoom: 2, maxZoom: undefined });
    r.setOverride("a", { visible: true, opacity: 0.25 });
    expect(r.effective("a")).toMatchObject({ visible: true, opacity: 0.25 });
    expect(r.effective("missing")).toBeUndefined();
  });

  it("notifies subscribers on an override, and keeps it across re-registration", () => {
    const r = new LayerRegistry();
    const off = r.register({ id: "a", kind: "maplibre", create: () => null });
    const fn = vi.fn();
    r.subscribe(fn);
    r.setOverride("a", { visible: false });
    expect(fn).toHaveBeenCalledTimes(1);
    off();
    r.register({ id: "a", kind: "maplibre", create: () => null });
    expect(r.effective("a")?.visible).toBe(false);
  });

  it("applies new shared props through update, keeping the stack place", () => {
    const r = new LayerRegistry();
    r.register({ id: "a", kind: "maplibre", create: () => null });
    r.register({ id: "b", kind: "maplibre", create: () => null });
    r.update("a", { style: { visible: false, opacity: 0.3, beforeLabels: true } });
    expect(r.effective("a")).toMatchObject({ visible: false, opacity: 0.3 });
    expect(r.stack().map((s) => s.id)).toEqual(["a", "b"]);
    expect(r.stack()[0]!.beforeLabels).toBe(true);
  });

  it("passes the effective state to create", () => {
    const r = new LayerRegistry();
    const create = vi.fn(() => null);
    r.register({ id: "a", kind: "deck", style: { opacity: 0.4 }, create });
    r.create("a", "labels", { visible: true, opacity: 0.4 });
    expect(create).toHaveBeenCalledWith({ beforeId: "labels", visible: true, opacity: 0.4 });
  });

  it("moves a layer within its band and clamps at the band boundary", () => {
    const r = new LayerRegistry();
    r.register({ id: "low", kind: "maplibre", style: { beforeLabels: true }, create: () => null });
    r.register({ id: "u1", kind: "maplibre", create: () => null });
    r.register({ id: "u2", kind: "maplibre", create: () => null });
    expect(r.clampMove("u2", 0)).toBe(1);
    expect(r.clampMove("low", 2)).toBe(0);
    // u2 asked for the lower band's slot; it stops at the bottom of the upper band.
    r.moveTo("u2", 0);
    expect(r.stack().map((s) => s.id)).toEqual(["low", "u2", "u1"]);
    r.moveTo("u1", 2);
    expect(r.stack().map((s) => s.id)).toEqual(["low", "u2", "u1"]);
    r.moveTo("u1", 0);
    expect(r.stack().map((s) => s.id)).toEqual(["low", "u1", "u2"]);
  });

  it("puts the basemap labels position into the stack, and clears it", () => {
    const r = new LayerRegistry();
    r.register({ id: "low", kind: "maplibre", style: { beforeLabels: true }, create: () => null });
    r.register({ id: "u", kind: "maplibre", create: () => null });
    expect(r.stack()[0]!.beforeId).toBeUndefined();
    r.setLabelsId("labels");
    expect(r.stack()[0]!.beforeId).toBe("labels");
    expect(r.labelsId()).toBe("labels");
    r.setLabelsId(undefined);
    expect(r.stack()[0]).toMatchObject({ id: "low", beforeLabels: true, beforeId: undefined });
  });
});

describe("LayerRegistry period", () => {
  it("stores a non-default period field and returns it with its value", () => {
    const r = new LayerRegistry();
    r.setPeriod("proj_x", { field: "year", value: "2024" });
    expect(r.period("proj_x")).toEqual({ field: "year", value: "2024" });
    expect(r.period("ds_other")).toBeUndefined();
  });

  it("returns the same object until the period changes", () => {
    const r = new LayerRegistry();
    r.setPeriod("proj_x", { field: "period", value: "2019" });
    const first = r.period("proj_x");
    expect(r.period("proj_x")).toBe(first);
    r.setPeriod("proj_x", { field: "period", value: "2019" });
    expect(r.period("proj_x")).toBe(first);
    r.setPeriod("proj_x", { field: "period", value: "2020" });
    expect(r.period("proj_x")).not.toBe(first);
  });

  it("notifies subscribers on change only, and clears on undefined", () => {
    const r = new LayerRegistry();
    const fn = vi.fn();
    r.subscribe(fn);
    r.setPeriod("proj_x", undefined);
    expect(fn).not.toHaveBeenCalled();
    r.setPeriod("proj_x", { field: "period", value: "2019" });
    expect(fn).toHaveBeenCalledTimes(1);
    r.setPeriod("proj_x", { field: "period", value: "2019" });
    expect(fn).toHaveBeenCalledTimes(1);
    r.setPeriod("proj_x", undefined);
    expect(r.period("proj_x")).toBeUndefined();
    expect(fn).toHaveBeenCalledTimes(2);
  });

  it("keeps the period apart from the user's overrides", () => {
    const r = new LayerRegistry();
    r.register({ id: "a", kind: "deck", create: () => null });
    r.setPeriod("proj_x", { field: "period", value: "2019" });
    expect(r.override("a")).toBeUndefined();
  });
});

describe("LayerRegistry scenario", () => {
  it("starts with no scenario and tells subscribers when one is set", () => {
    const registry = new LayerRegistry();
    const seen = vi.fn();
    registry.subscribe(seen);
    expect(registry.getScenario()).toBeUndefined();
    registry.setScenario("low");
    expect(registry.getScenario()).toBe("low");
    expect(seen).toHaveBeenCalledTimes(1);
  });

  it("does not notify again when the scenario is unchanged", () => {
    const registry = new LayerRegistry();
    registry.setScenario("high");
    const seen = vi.fn();
    registry.subscribe(seen);
    registry.setScenario("high");
    expect(seen).not.toHaveBeenCalled();
  });
});

describe("LayerRegistry projected marks", () => {
  it("reports a projected tag only for a visible, projected layer that has not failed", () => {
    const r = new LayerRegistry();
    expect(r.anyProjectedVisible()).toBe(false);
    r.register({ id: "a", kind: "deck", create: () => null, meta: { projected: true } });
    expect(r.anyProjectedVisible()).toBe(true);
    r.setOverride("a", { visible: false });
    expect(r.anyProjectedVisible()).toBe(false);
    r.setOverride("a", { visible: true });
    r.setStatus("a", { status: "error", error: { code: "x", message: "m" } });
    expect(r.anyProjectedVisible()).toBe(false);
  });

  it("ignores an observed layer", () => {
    const r = new LayerRegistry();
    r.register({ id: "a", kind: "deck", create: () => null, meta: { projected: false } });
    expect(r.anyProjectedVisible()).toBe(false);
  });
});
