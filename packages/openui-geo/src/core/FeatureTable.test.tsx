// @vitest-environment jsdom
import { act, createElement, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { FeatureTable, type FeatureTableColumn } from "./FeatureTable";
import { GeoProvider } from "./provider";
import { GeoAnswer, useFeatureInteraction, type GeoSelectParams } from "./interaction";

// Vitest runs from the package directory (pnpm -C packages/openui-geo).
const recorded = JSON.parse(
  readFileSync(resolve(process.cwd(), "../../testdata/rows/ward_top5_rows.json"), "utf8"),
) as { rows: Record<string, unknown>[] };

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

const TOP5_COLUMNS: FeatureTableColumn[] = [
  { name: "ward_name", label: "Ward" },
  { name: "observed_2024", label: "2024 observed", format: "number" },
  { name: "projected_2030", label: "2030 projected", format: "number", projected: true },
  { name: "change", label: "Change", format: "signed percent" },
  { name: "low", label: "Low – high range", format: "range", highField: "high" },
  { name: "high" },
];

const TOP5_QUERY =
  'SELECT feature_id, ward_name, observed_2024, projected_2030, change, low, high FROM ds_wards ORDER BY change DESC LIMIT 5';

/** A stand-in layer on ds_wards: one element per feature, wired the way a real layer will be. */
function FakeWards({ onSelect }: { onSelect?: (p: GeoSelectParams) => void }) {
  const { hoveredId, setHovered, select } = useFeatureInteraction("ds_wards", onSelect);
  return createElement(
    "ul",
    { "data-testid": "fake-layer" },
    recorded.rows.map((r) => {
      const id = r.feature_id as string;
      return createElement(
        "li",
        {
          key: id,
          "data-id": id,
          "data-highlighted": String(hoveredId === id),
          onMouseEnter: () => setHovered(id),
          onMouseLeave: () => setHovered(null),
          onClick: () => select(id),
        },
        id,
      );
    }),
  );
}

let root: Root | undefined;
let host: HTMLElement;

async function mount(node: ReactNode, fetchImpl: typeof fetch = async () => json(recorded)) {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(createElement(GeoProvider, { endpoint: "http://geo.test", fetch: fetchImpl }, node));
  });
}

afterEach(async () => {
  await act(async () => root?.unmount());
  host?.remove();
  root = undefined;
});

async function settle() {
  await act(async () => {
    await new Promise((r) => setTimeout(r, 0));
  });
}

const rowsText = () =>
  [...host.querySelectorAll("tbody tr")].map((tr) => [...tr.children].map((c) => c.textContent));

// The provider also reads /v1/version once per endpoint; these tests count the data calls only.
const dataCalls = (f: { mock: { calls: unknown[][] } }) =>
  f.mock.calls.filter((c) => !String(c[0]).endsWith("/v1/version"));
describe("FeatureTable", () => {
  it("renders the top-5 query with the mockup formats (text snapshot)", async () => {
    await mount(
      createElement(FeatureTable, { query: TOP5_QUERY, columns: TOP5_COLUMNS, sortBy: "change", limit: 5 }),
    );
    await settle();
    expect(rowsText()).toStrictEqual([
      ["Embakasi North", "3,120", "4,410", "+41%", "3,900 – 4,950"],
      ["Makadara", "2,480", "3,140", "+27%", "2,950 – 3,330"],
      ["Embakasi East", "2,910", "3,620", "+24%", "3,380 – 3,860"],
      ["South B", "1,760", "2,170", "+23%", "2,040 – 2,300"],
      ["Lang'ata", "1,540", "1,800", "+17%", "1,700 – 1,890"],
    ]);
    const headers = [...host.querySelectorAll("thead th")];
    expect(headers.map((h) => h.textContent)).toStrictEqual([
      "Ward",
      "2024 observed",
      "2030 projectedProjected",
      "Change",
      "Low – high range",
    ]);
    expect(headers.every((h) => h.getAttribute("scope") === "col")).toBe(true);
  });

  it("right-aligns numbers and gives signed changes a strong colour", async () => {
    await mount(createElement(FeatureTable, { query: TOP5_QUERY, columns: TOP5_COLUMNS, limit: 5 }));
    await settle();
    const firstRow = host.querySelector("tbody tr")!;
    const [, observed, , change] = [...firstRow.children] as HTMLElement[];
    expect(observed!.style.textAlign).toBe("right");
    expect(change!.style.color).toBe("rgb(154, 52, 18)");
  });

  it("shows a minus sign for a negative change and a range with an en dash", async () => {
    const rows = [{ feature_id: "x", ward_name: "Down", observed_2024: 10, projected_2030: 9, change: -0.05, low: 8, high: 9 }];
    await mount(
      createElement(FeatureTable, { query: "SELECT 1", columns: TOP5_COLUMNS, limit: 5 }),
      async () => json({ rows }),
    );
    await settle();
    expect(rowsText()).toStrictEqual([["Down", "10", "9", "−5%", "8 – 9"]]);
  });

  it("limits the rows shown and sorts query rows on the client", async () => {
    const rows = [
      { feature_id: "a", ward_name: "Low", observed_2024: 1, projected_2030: 1, change: 0.1, low: 1, high: 1 },
      { feature_id: "b", ward_name: "High", observed_2024: 1, projected_2030: 1, change: 0.9, low: 1, high: 1 },
      { feature_id: "c", ward_name: "Mid", observed_2024: 1, projected_2030: 1, change: 0.5, low: 1, high: 1 },
    ];
    await mount(
      createElement(FeatureTable, { query: "SELECT 1", columns: TOP5_COLUMNS, sortBy: "change", limit: 2 }),
      async () => json({ rows }),
    );
    await settle();
    expect(rowsText().map((r) => r[0])).toStrictEqual(["High", "Mid"]);
  });

  it("sends the limit and a dataset SQL that selects declared columns only", async () => {
    const f = vi.fn(async () => json(recorded));
    await mount(
      createElement(FeatureTable, { dataset: "ds_wards", columns: TOP5_COLUMNS, sortBy: "change", limit: 5 }),
      f as unknown as typeof fetch,
    );
    await settle();
    const body = JSON.parse((dataCalls(f)[0] as unknown as [string, RequestInit])[1].body as string);
    expect(body.format).toBe("json");
    expect(body.limit).toBe(5);
    expect(body.sql).toBe(
      'SELECT "ward_name", "observed_2024", "projected_2030", "change", "low", "high" FROM ds_wards ORDER BY "change" DESC LIMIT 5',
    );
    expect(body.sql).not.toContain("*");
  });

  it("marks only the flagged projected column", async () => {
    await mount(createElement(FeatureTable, { query: TOP5_QUERY, columns: TOP5_COLUMNS, limit: 5 }));
    await settle();
    const tagged = [...host.querySelectorAll("thead th")].filter((th) => th.textContent?.includes("Projected"));
    expect(tagged).toHaveLength(1);
    expect(tagged[0]!.textContent).toContain("2030 projected");
  });

  it("row hover and feature hover highlight each other inside one answer", async () => {
    await mount(
      createElement(
        GeoAnswer,
        null,
        createElement(FakeWards),
        createElement(FeatureTable, { query: TOP5_QUERY, linkDataset: "ds_wards", columns: TOP5_COLUMNS, limit: 5 }),
      ),
    );
    await settle();
    const feature = host.querySelector<HTMLElement>('[data-testid="fake-layer"] [data-id="ward-makadara"]')!;
    const row = host.querySelector<HTMLElement>('tbody tr[data-feature-id="ward-makadara"]')!;
    const highlightedRow = () => host.querySelector('tbody tr[style*="background"]')?.getAttribute("data-feature-id");

    await act(async () => feature.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    expect(feature.dataset.highlighted).toBe("true");
    expect(highlightedRow()).toBe("ward-makadara");
    await act(async () => feature.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body })));
    expect(highlightedRow()).toBeUndefined();

    await act(async () => row.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    expect(feature.dataset.highlighted).toBe("true");
    await act(async () => row.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body })));
    expect(feature.dataset.highlighted).toBe("false");

    await act(async () => row.dispatchEvent(new FocusEvent("focusin", { bubbles: true })));
    expect(feature.dataset.highlighted).toBe("true");
    await act(async () => row.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
    expect(feature.dataset.highlighted).toBe("false");
  });

  it("row focus highlights the feature like hover does", async () => {
    await mount(
      createElement(
        GeoAnswer,
        null,
        createElement(FakeWards),
        createElement(FeatureTable, { query: TOP5_QUERY, linkDataset: "ds_wards", columns: TOP5_COLUMNS, limit: 5 }),
      ),
    );
    await settle();
    const row = host.querySelector<HTMLElement>('tbody tr[data-feature-id="ward-south-b"]')!;
    const feature = host.querySelector<HTMLElement>('[data-id="ward-south-b"]')!;
    await act(async () => row.focus());
    expect(feature.dataset.highlighted).toBe("true");
    await act(async () => row.blur());
    expect(feature.dataset.highlighted).toBe("false");
  });

  it("gives the table header and body semantic table roles", async () => {
    await mount(createElement(FeatureTable, { query: TOP5_QUERY, columns: TOP5_COLUMNS, limit: 5 }));
    await settle();
    expect(host.querySelector("table")).not.toBeNull();
    expect(host.querySelectorAll('tbody th[scope="row"]')).toHaveLength(5);
  });

  it("shows a loading status, then an error with the readable query message", async () => {
    await mount(
      createElement(FeatureTable, { dataset: "ds_wards", columns: TOP5_COLUMNS, limit: 5 }),
      () => new Promise<Response>(() => {}),
    );
    expect(host.querySelector('[role="status"]')?.textContent).toBe("Loading rows");

    await act(async () => root!.unmount());
    host.remove();
    root = undefined;
    await mount(
      createElement(FeatureTable, { dataset: "ds_wards", columns: TOP5_COLUMNS, limit: 5 }),
      async () => json({ error: { code: "query_timeout", message: "timed out after 5s" } }, 504),
    );
    await settle();
    const alert = host.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain("The query took too long and was stopped.");
    expect(alert?.textContent).toContain("couldn't be loaded");
  });

  it("renders unlinked with a note when a dataset table has no idField", async () => {
    await mount(
      createElement(FeatureTable, { dataset: "ds_wards", columns: TOP5_COLUMNS, sortBy: "change", limit: 5 }),
    );
    await settle();
    expect(host.querySelector("tbody tr")!.hasAttribute("tabindex")).toBe(false);
    expect(host.textContent).toContain("Set idField to the feature id column to link them.");
    expect(rowsText()).toHaveLength(5);
  });

  it("renders unlinked with a note when a query has no id column", async () => {
    const rows = [{ ward_name: "No id", observed_2024: 1, projected_2030: 1, change: 0, low: 1, high: 1 }];
    await mount(
      createElement(FeatureTable, { query: "SELECT 1", linkDataset: "ds_wards", columns: TOP5_COLUMNS, limit: 5 }),
      async () => json({ rows }),
    );
    await settle();
    expect(host.textContent).toContain("The query needs a feature_id or id column.");
    expect(rowsText()).toHaveLength(1);
  });
});
