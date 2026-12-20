// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { GeoMapContext, LayerRegistry, usePeriod } from "./layer-registry";
import { GeoProvider } from "./provider";
import { PLAY_INTERVAL_MS, TimeSlider, type TimeSliderProps } from "./TimeSlider";

// Years 2019 to 2030, observed to 2024: the period range of testdata/projection_sample.parquet.
const BRIEF = {
  id: "proj_wards",
  periods: Array.from({ length: 12 }, (_, i) => ({ period: String(2019 + i), is_projected: 2019 + i > 2024 })),
};
const YEARS = Array.from({ length: 12 }, (_, i) => String(2019 + i));

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  vi.useRealTimers();
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

// The provider also reads /v1/version once per endpoint; these tests count the data calls only.
const dataCalls = (f: { mock: { calls: unknown[][] } }) =>
  f.mock.calls.filter((c) => !String(c[0]).endsWith("/v1/version"));
/** Every URL the stub server saw. The stepping test asserts on it. */
let urls: string[] = [];
function stubFetch(brief: unknown = BRIEF) {
  return vi.fn(async (input: RequestInfo | URL) => {
    const url = String(input);
    urls.push(url);
    if (url.endsWith("/v1/datasets/proj_wards/brief?detail=full")) return json(brief);
    return json({ error: { code: "not_found", message: "no" } }, 404);
  });
}

let registry: LayerRegistry;
/** A bound consumer: what a layer sees through usePeriod, in the order it was seen. */
let seen: (string | undefined)[] = [];
function Consumer({ dataset }: { dataset: string }) {
  const period = usePeriod(dataset);
  seen.push(period?.value);
  return null;
}

function mount(props: Partial<TimeSliderProps> = {}, fetch = stubFetch(), consumer = true) {
  registry = new LayerRegistry();
  seen = [];
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  const children = [
    createElement(TimeSlider, { key: "slider", dataset: "proj_wards", ...props }),
    consumer ? createElement(Consumer, { key: "consumer", dataset: "proj_wards" }) : null,
  ];
  act(() => {
    root!.render(
      createElement(
        GeoProvider,
        { endpoint: "http://geo.test", fetch: fetch as unknown as typeof globalThis.fetch },
        createElement(GeoMapContext.Provider, { value: { registry, map: null } }, ...children),
      ),
    );
  });
  return { fetch, host };
}

/** Lets the brief request and its promise chain settle, without advancing timers. */
async function settle() {
  await act(async () => {
    for (let i = 0; i < 20; i++) await Promise.resolve();
  });
}

const slider = (host: HTMLElement) => host.querySelector('input[type="range"]') as HTMLInputElement;
const key = (host: HTMLElement, k: string) => {
  act(() => {
    slider(host).dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  });
};
const playButton = (host: HTMLElement) => host.querySelector("button") as HTMLButtonElement;

describe("TimeSlider", () => {
  it("loads the periods and selects the last one by default", async () => {
    const { host } = mount();
    await settle();
    expect(slider(host).max).toBe("11");
    expect(slider(host).value).toBe("11");
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2030, projected");
    expect(registry.period("proj_wards")).toEqual({ field: "period", value: "2030" });
  });

  it("starts on the named period when initial is set", async () => {
    const { host } = mount({ initial: 2022 });
    await settle();
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2022, observed");
    expect(registry.period("proj_wards")?.value).toBe("2022");
  });

  it("steps with the arrow, Home and End keys and sets aria-valuetext", async () => {
    const { host } = mount({ initial: 2019 });
    await settle();
    key(host, "ArrowRight");
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2020, observed");
    key(host, "ArrowUp");
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2021, observed");
    key(host, "ArrowLeft");
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2020, observed");
    key(host, "End");
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2030, projected");
    key(host, "Home");
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2019, observed");
    key(host, "ArrowLeft");
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2019, observed");
  });

  it("draws a solid observed track, a dashed projected track and a dot at the last observed period", async () => {
    const { host } = mount({ initial: 2019 });
    await settle();
    const lines = [...host.querySelectorAll("line")];
    const solid = lines.filter((l) => !l.getAttribute("stroke-dasharray"));
    const dashed = lines.filter((l) => l.getAttribute("stroke-dasharray") === "6 5");
    expect(solid).toHaveLength(1);
    expect(dashed).toHaveLength(1);
    // 2024 is index 5 of 12 periods: 5 / 11 of the track.
    expect(solid[0]!.getAttribute("x2")).toBe("45.45454545454545%");
    expect(dashed[0]!.getAttribute("x1")).toBe("45.45454545454545%");
    expect(host.querySelectorAll("circle")).toHaveLength(1);
  });

  it("shows the Projected tag and the bold selected label only for a projected period", async () => {
    const { host } = mount({ initial: 2019 });
    await settle();
    expect(host.textContent).not.toContain("Projected");
    key(host, "End");
    expect(host.textContent).toContain("Projected");
    expect(host.querySelector("strong")?.textContent).toBe("2030");
  });

  it("does not fetch anything per step beyond the one brief read", async () => {
    urls = [];
    const fetch = stubFetch();
    const { host } = mount({ initial: 2019 }, fetch);
    await settle();
    for (let i = 0; i < YEARS.length - 1; i++) key(host, "ArrowRight");
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2030, projected");
    expect(dataCalls(fetch)).toHaveLength(1);
    expect(urls.filter((u) => !u.endsWith("/v1/version"))).toEqual(["http://geo.test/v1/datasets/proj_wards/brief?detail=full"]);
    expect(urls.some((u) => /tiles|query|tool|llm/.test(u))).toBe(false);
  });

  it("a bound consumer reads every period from 2019 to 2030 as the slider steps", async () => {
    const { host } = mount({ initial: 2019 });
    await settle();
    for (let i = 0; i < YEARS.length - 1; i++) {
      key(host, "ArrowRight");
    }
    // The consumer renders each change once, so its log is the distinct values in order.
    expect(seen.filter((v, i) => v !== undefined && v !== seen[i - 1])).toEqual(YEARS);
  });

  it("autoplay steps to the end and stops there", async () => {
    vi.useFakeTimers();
    const { host } = mount({ initial: 2028, autoplay: true });
    await settle();
    expect(playButton(host).getAttribute("aria-label")).toBe("Pause");
    // Autoplay starts from the named period; two steps reach 2030, the last, and then it stops.
    // Each tick is its own act, so React renders the step before the next timer is scheduled.
    for (let i = 0; i < 2; i++) await act(async () => vi.advanceTimersByTime(PLAY_INTERVAL_MS));
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2030, projected");
    expect(playButton(host).getAttribute("aria-label")).toBe("Play through years");
    await act(async () => vi.advanceTimersByTime(PLAY_INTERVAL_MS * 5));
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2030, projected");
  });

  it("autoplay starts from the first period when no initial is set", async () => {
    vi.useFakeTimers();
    const { host } = mount({ autoplay: true });
    await settle();
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2019, observed");
    await act(async () => vi.advanceTimersByTime(PLAY_INTERVAL_MS));
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2020, observed");
  });

  it("pauses when the play button is pressed, and plays again from the start at the end", async () => {
    vi.useFakeTimers();
    const { host } = mount({ initial: 2019, autoplay: true });
    await settle();
    act(() => playButton(host).click());
    expect(playButton(host).getAttribute("aria-label")).toBe("Play through years");
    const paused = slider(host).getAttribute("aria-valuetext");
    await act(async () => vi.advanceTimersByTime(PLAY_INTERVAL_MS * 3));
    expect(slider(host).getAttribute("aria-valuetext")).toBe(paused);
    key(host, "End");
    act(() => playButton(host).click());
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2019, observed");
    expect(playButton(host).getAttribute("aria-label")).toBe("Pause");
  });

  it("does not autoplay under reduced motion", async () => {
    vi.useFakeTimers();
    vi.spyOn(window, "matchMedia").mockImplementation(
      (q: string) => ({ matches: q.includes("reduce"), media: q, addEventListener() {}, removeEventListener() {} }) as unknown as MediaQueryList,
    );
    const { host } = mount({ initial: 2019, autoplay: true });
    await settle();
    expect(playButton(host).getAttribute("aria-label")).toBe("Play through years");
    await act(async () => vi.advanceTimersByTime(PLAY_INTERVAL_MS * 5));
    expect(slider(host).getAttribute("aria-valuetext")).toBe("2019, observed");
  });

  it("clears the period when it unmounts, so layers go back to unfiltered", async () => {
    const { host } = mount({ initial: 2020 });
    await settle();
    expect(registry.period("proj_wards")?.value).toBe("2020");
    act(() => root!.unmount());
    root = undefined;
    expect(registry.period("proj_wards")).toBeUndefined();
    expect(host.innerHTML).toBe("");
  });

  it("shows the brief's problem in an alert and sets no period when the brief has no periods", async () => {
    const { host } = mount({}, stubFetch({ id: "proj_wards" }));
    await settle();
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("Can't step through this dataset");
    expect(registry.period("proj_wards")).toBeUndefined();
  });

  it("never imports the LLM helpers or a tools route (rule 6)", () => {
    const source = readFileSync(join(__dirname, "TimeSlider.tsx"), "utf8");
    expect(source).not.toMatch(/from\s+["'][^"']*\bllm["']/);
    expect(source).not.toMatch(/\/v1\/(tools|llm)/);
  });
});
