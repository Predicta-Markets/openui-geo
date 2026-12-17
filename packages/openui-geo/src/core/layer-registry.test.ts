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
