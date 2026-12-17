// @vitest-environment jsdom
import { act, createElement, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { GeoAnswer, useFeatureInteraction, type GeoSelectParams } from "./interaction";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

/** A stand-in layer: one element per feature, with hover and click wired like a real layer would. */
function FakeLayer({
  dataset,
  ids,
  onSelect,
  extra,
}: {
  dataset: string;
  ids: string[];
  onSelect?: (p: GeoSelectParams) => void;
  extra?: { period?: string; scenario?: string };
}) {
  const { hoveredId, setHovered, select } = useFeatureInteraction(dataset, onSelect);
  return createElement(
    "div",
    { "data-layer": dataset },
    ids.map((id) =>
      createElement("button", {
        key: id,
        type: "button",
        "data-id": id,
        "data-highlighted": String(hoveredId === id),
        onMouseEnter: () => setHovered(id),
        onMouseLeave: () => setHovered(null),
        onClick: () => select(id, extra),
      }, id),
    ),
  );
}

let root: Root | undefined;
let host: HTMLElement;

function mount(node: ReactNode) {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  return act(async () => root!.render(node));
}

afterEach(async () => {
  await act(async () => root?.unmount());
  host?.remove();
  root = undefined;
});

const el = (dataset: string, id: string) =>
  host.querySelector<HTMLButtonElement>(`[data-layer="${dataset}"] [data-id="${id}"]`)!;
const highlighted = (dataset: string, id: string) => el(dataset, id).dataset.highlighted;

async function hover(target: HTMLElement) {
  await act(async () => target.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
}
async function leave(target: HTMLElement) {
  await act(async () => target.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body })));
}

describe("feature interaction, scoped per answer", () => {
  it("hover in a layer highlights the id on the same dataset, and not on another dataset", async () => {
    await mount(
      createElement(
        GeoAnswer,
        null,
        createElement(FakeLayer, { dataset: "ds_wards", ids: ["a", "b"] }),
        createElement(FakeLayer, { dataset: "ds_other", ids: ["a"] }),
      ),
    );
    await hover(el("ds_wards", "a"));
    expect(highlighted("ds_wards", "a")).toBe("true");
    expect(highlighted("ds_wards", "b")).toBe("false");
    expect(highlighted("ds_other", "a")).toBe("false");
    await leave(el("ds_wards", "a"));
    expect(highlighted("ds_wards", "a")).toBe("false");
  });

  it("two answers that use the same dataset do not highlight each other", async () => {
    await mount(
      createElement(
        "div",
        null,
        createElement(GeoAnswer, null, createElement(FakeLayer, { dataset: "ds_wards", ids: ["a"] })),
        createElement(GeoAnswer, null, createElement(FakeLayer, { dataset: "ds_wards", ids: ["a"] })),
      ),
    );
    const [first, second] = [...host.querySelectorAll<HTMLButtonElement>('[data-id="a"]')];
    await hover(first!);
    expect(first!.dataset.highlighted).toBe("true");
    expect(second!.dataset.highlighted).toBe("false");
  });

  it("outside a GeoAnswer a component highlights only itself", async () => {
    await mount(
      createElement(
        "div",
        null,
        createElement(FakeLayer, { dataset: "ds_wards", ids: ["a"] }),
        createElement(FakeLayer, { dataset: "ds_wards", ids: ["a"] }),
      ),
    );
    const [first, second] = [...host.querySelectorAll<HTMLButtonElement>('[data-id="a"]')];
    await hover(first!);
    expect(first!.dataset.highlighted).toBe("true");
    expect(second!.dataset.highlighted).toBe("false");
  });

  it("select calls onSelect with exactly dataset and feature_id when period and scenario are unset", async () => {
    const onSelect = vi.fn();
    await mount(createElement(GeoAnswer, null, createElement(FakeLayer, { dataset: "ds_wards", ids: ["a"], onSelect })));
    await act(async () => el("ds_wards", "a").click());
    expect(onSelect).toHaveBeenCalledTimes(1);
    const params = onSelect.mock.calls[0]![0];
    expect(params).toStrictEqual({ dataset: "ds_wards", feature_id: "a" });
    expect(Object.keys(params)).toEqual(["dataset", "feature_id"]);
  });

  it("select includes period and scenario when they are set", async () => {
    const onSelect = vi.fn();
    await mount(
      createElement(GeoAnswer, null, createElement(FakeLayer, {
        dataset: "ds_wards",
        ids: ["a"],
        onSelect,
        extra: { period: "2030", scenario: "baseline" },
      })),
    );
    await act(async () => el("ds_wards", "a").click());
    expect(onSelect.mock.calls[0]![0]).toStrictEqual({
      dataset: "ds_wards",
      feature_id: "a",
      period: "2030",
      scenario: "baseline",
    });
  });
});
