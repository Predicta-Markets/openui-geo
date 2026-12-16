import { describe, expect, it, vi } from "vitest";
import { RequestCache } from "./cache";

describe("RequestCache", () => {
  it("shares in-flight and settled results", async () => {
    const c = new RequestCache("e");
    const load = vi.fn(async () => 1);
    const [a, b] = await Promise.all([c.get("k", "x", load), c.get("k", "x", load)]);
    expect([a, b]).toEqual([1, 1]);
    await c.get("k", "x", load);
    expect(load).toHaveBeenCalledTimes(1);
    await c.get("k", "y", load);
    expect(load).toHaveBeenCalledTimes(2);
  });
  it("does not cache failures", async () => {
    const c = new RequestCache("e");
    const load = vi.fn().mockRejectedValueOnce(new Error("x")).mockResolvedValueOnce(2);
    await expect(c.get("k", "x", load)).rejects.toThrow("x");
    expect(await c.get("k", "x", load)).toBe(2);
  });
  it("clear refetches", async () => {
    const c = new RequestCache("e");
    const load = vi.fn(async () => 1);
    await c.get("k", "x", load);
    c.clear();
    await c.get("k", "x", load);
    expect(load).toHaveBeenCalledTimes(2);
  });
});
