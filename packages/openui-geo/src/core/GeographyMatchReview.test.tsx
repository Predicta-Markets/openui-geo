// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { MatchView } from "./api-types";
import { acceptAllEligible, GeographyMatchReview, resolutionOf, type MatchResolution } from "./GeographyMatchReview";
import { GeoProvider } from "./provider";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  document.body.innerHTML = "";
  vi.useRealTimers();
});

const JOIN = "ds_0123456789abcdef";
const TARGET = "bnd_ke_adm3_2022";

function view(over: Partial<MatchView> = {}): MatchView {
  return {
    join: JOIN,
    source: "ds_messy",
    column: "ward_name",
    target: TARGET,
    level: "ward",
    vintage: "2022",
    unmatched_rows: 5,
    total_rows: 1462,
    accept_all_threshold: 0.8,
    rows: [
      {
        value: "Embakasi Nth",
        row_count: 25,
        status: "suggested",
        code: "KE047002",
        name: null,
        confidence: 0.91,
        candidates: [
          { code: "KE047002", name: "Embakasi North", score: 0.91 },
          { code: "KE047003", name: "Langata", score: 0.52 },
        ],
      },
      {
        value: "Lang'ata Rd",
        row_count: 60,
        status: "suggested",
        code: "KE047003",
        name: null,
        confidence: 0.64,
        candidates: [{ code: "KE047003", name: "Langata", score: 0.64 }],
      },
      {
        value: "KISUMU TOWN",
        row_count: 40,
        status: "unmatched",
        code: null,
        name: null,
        confidence: null,
        candidates: [],
      },
      {
        value: "Nairobi CBD",
        row_count: 12,
        status: "auto",
        code: "KE047001",
        name: "Nairobi Central",
        confidence: 1,
        candidates: [{ code: "KE047001", name: "Nairobi Central", score: 1 }],
      },
    ],
    ...over,
  };
}

interface Call {
  method: string;
  url: string;
  body: unknown;
}

/** A fake geo-server: `handle` answers each request; every call is recorded. */
function fakeServer(handle: (c: Call) => { status?: number; body: unknown }) {
  const calls: Call[] = [];
  const fetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const c: Call = {
      method: init?.method ?? "GET",
      url: String(input).replace("https://geo.test", ""),
      body: init?.body ? JSON.parse(init.body as string) : undefined,
    };
    calls.push(c);
    const r = handle(c);
    return new Response(JSON.stringify(r.body), {
      status: r.status ?? 200,
      headers: { "content-type": "application/json" },
    });
  });
  return { fetch, calls };
}

async function settle() {
  await act(async () => {
    await new Promise((r) => setTimeout(r, 10));
  });
}

async function mount(props: { joinId?: string; onResolved?: (r: MatchResolution) => void }, server: ReturnType<typeof fakeServer>) {
  const el = document.createElement("div");
  document.body.appendChild(el);
  root = createRoot(el);
  await act(async () => {
    root!.render(
      createElement(
        GeoProvider,
        { endpoint: "https://geo.test", fetch: server.fetch },
        createElement(GeographyMatchReview, { joinId: props.joinId ?? JOIN, onResolved: props.onResolved }),
      ),
    );
  });
  await settle();
  return el;
}

function button(el: HTMLElement, label: string): HTMLButtonElement {
  const b = [...el.querySelectorAll("button")].find((x) => x.textContent === label);
  if (!b) throw new Error(`no button ${label}`);
  return b as HTMLButtonElement;
}

function rowOf(el: HTMLElement, value: string): HTMLTableRowElement {
  const r = [...el.querySelectorAll("tbody > tr")].find((x) => x.querySelector("th")?.textContent === value);
  if (!r) throw new Error(`no row ${value}`);
  return r as HTMLTableRowElement;
}

async function click(b: HTMLButtonElement) {
  await act(async () => {
    b.click();
  });
  await settle();
}

describe("GeographyMatchReview", () => {
  it("shows the header, the target line, and every row with its suggestion", async () => {
    const server = fakeServer(() => ({ body: view() }));
    const el = await mount({}, server);
    expect(el.textContent).toContain("5 of 1,462 rows didn't match a ward");
    expect(el.textContent).toContain(`Target: ${TARGET} (2022).`);
    expect(rowOf(el, "Embakasi Nth").textContent).toContain("Embakasi North");
    expect(rowOf(el, "KISUMU TOWN").textContent).toContain("No match in this geography");
    expect(server.calls[0]).toMatchObject({ method: "GET", url: `/v1/geographies/match/${JOIN}` });
  });

  it("colours the confidence chip green at or above 0.8 and amber below", async () => {
    const server = fakeServer(() => ({ body: view() }));
    const el = await mount({}, server);
    const high = [...rowOf(el, "Embakasi Nth").querySelectorAll("span")].find((s) => s.textContent === "0.91")!;
    const low = [...rowOf(el, "Lang'ata Rd").querySelectorAll("span")].find((s) => s.textContent === "0.64")!;
    expect(high.style.color).toBe("rgb(22, 101, 52)");
    expect(high.style.background).toContain("236, 253, 243");
    expect(low.style.color).toBe("rgb(146, 64, 14)");
    expect(low.style.background).toContain("255, 251, 235");
  });

  it("accepts a suggestion with one PATCH and reports the join's state", async () => {
    const resolved = vi.fn();
    const accepted = view({
      unmatched_rows: 4,
      rows: view().rows.map((r) => (r.value === "Embakasi Nth" ? { ...r, status: "accepted" } : r)),
    });
    const server = fakeServer((c) => (c.method === "PATCH" ? { body: accepted } : { body: view() }));
    const el = await mount({ onResolved: resolved }, server);
    await click(button(rowOf(el, "Embakasi Nth"), "Accept"));
    expect(server.calls.at(-1)).toMatchObject({
      method: "PATCH",
      url: `/v1/geographies/match/${JOIN}`,
      body: { action: "accept", value: "Embakasi Nth" },
    });
    expect(resolved).toHaveBeenCalledTimes(1);
    const r = resolved.mock.calls[0]![0] as MatchResolution;
    expect(r.join).toBe(JOIN);
    expect(r.accepted).toEqual([
      { value: "Embakasi Nth", code: "KE047002" },
      { value: "Nairobi CBD", code: "KE047001" },
    ]);
    expect(r.unmatched_rows).toBe(4);
  });

  it("leaves a row out of the map with one PATCH", async () => {
    const server = fakeServer((c) => (c.method === "PATCH" ? { body: view() } : { body: view() }));
    const el = await mount({}, server);
    await click(button(rowOf(el, "Lang'ata Rd"), "Leave out of map"));
    expect(server.calls.at(-1)).toMatchObject({ method: "PATCH", body: { action: "leave_out", value: "Lang'ata Rd" } });
  });

  it("searches the target's codes in the picker and chooses one", async () => {
    const server = fakeServer((c) => {
      if (c.url.includes("/codes")) {
        return { body: { codes: [{ code: "KE047005", name: "Westlands", parent_code: "KE047A" }] } };
      }
      return { body: view() };
    });
    const el = await mount({}, server);
    await click(button(rowOf(el, "KISUMU TOWN"), "Choose…"));
    const input = el.querySelector('input[type="search"]') as HTMLInputElement;
    expect(input).not.toBeNull();
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(input, "west");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 250));
    });
    await settle();
    const codeCall = server.calls.find((c) => c.url.includes("/codes"));
    expect(codeCall?.url).toBe(`/v1/boundaries/${TARGET}/codes?limit=20&q=west`);
    const option = [...el.querySelectorAll("button")].find((b) => b.textContent === "Westlands (KE047005)")!;
    await click(option);
    expect(server.calls.at(-1)).toMatchObject({ method: "PATCH", body: { action: "choose", value: "KISUMU TOWN", code: "KE047005" } });
  });

  it("keeps Draw map disabled and says why", async () => {
    const server = fakeServer(() => ({ body: view() }));
    const el = await mount({}, server);
    const draw = button(el, "Draw map");
    expect(draw.disabled).toBe(true);
    expect(el.textContent).toContain("Drawing matched areas on a map is not available yet.");
    expect(draw.getAttribute("aria-describedby")).toBe("geo-match-draw-help");
    expect(el.querySelector("#geo-match-draw-help")?.textContent).toBe("Drawing matched areas on a map is not available yet.");
  });

  it("shows the server's message when the join is not visible", async () => {
    const server = fakeServer(() => ({ status: 404, body: { error: { code: "not_found", message: "No such join.", detail: null } } }));
    const el = await mount({}, server);
    expect(el.querySelector('[role="alert"]')?.textContent).toBe("No such join.");
  });

  it("only offers bulk accept for untied suggestions at the threshold", () => {
    const [high, low] = view().rows;
    if (!high || !low) throw new Error("fixture rows missing");
    expect(acceptAllEligible(high, 0.8)).toBe(true);
    expect(acceptAllEligible(low, 0.8)).toBe(false);
    const tied = { ...high, candidates: [high.candidates[0]!, { ...high.candidates[0]!, code: "KE047099" }] };
    expect(acceptAllEligible(tied, 0.8)).toBe(false);
  });

  it("reports the join's rows in the join and the values left out", () => {
    const v = view({
      rows: view().rows.map((r) => (r.value === "Lang'ata Rd" ? { ...r, status: "left_out" as const } : r)),
    });
    const r = resolutionOf(v);
    expect(r.left_out).toEqual(["Lang'ata Rd"]);
    expect(r.accepted.map((a) => a.value)).toEqual(["Nairobi CBD"]);
  });
});
