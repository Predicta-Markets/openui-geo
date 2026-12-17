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
