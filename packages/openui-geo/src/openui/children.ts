import { defineComponent, type DefinedComponent } from "@openuidev/react-lang";
import { z } from "zod";

export type GeoChildKind = "layer" | "control";

/* eslint-disable @typescript-eslint/no-explicit-any */
interface Registered {
  component: DefinedComponent<any>;
  kind: GeoChildKind;
}

const registered: Registered[] = [];

/**
 * Layer and control cards call this once for each component that may sit inside a GeoMap.
 * The GeoMap `children` union is built from this list (see `geoChildRefs`).
 */
export function registerGeoChild(component: DefinedComponent<any>, kind: GeoChildKind): void {
  if (registered.some((r) => r.component.name === component.name)) return;
  registered.push({ component, kind });
}

export function geoChildren(): readonly Registered[] {
  return registered;
}

/** Typename of a parsed child element, or undefined for anything else. */
export function childTypeName(child: unknown): string | undefined {
  if (child && typeof child === "object") {
    const c = child as Record<string, unknown>;
    if (c.type === "element" && typeof c.typeName === "string") return c.typeName;
  }
  return undefined;
}

export const MAX_LAYERS = 8;

/** The `id` prop of a parsed layer element, when it has one (layers must not share it). */
function childId(child: unknown): string | undefined {
  const props = (child as { props?: { id?: unknown } } | undefined)?.props;
  return typeof props?.id === "string" ? props.id : undefined;
}

/**
 * Readable problems with a GeoMap's children: anything that is not a registered layer or
 * control, and more than MAX_LAYERS layers. OpenUI's own check leaves component slots that
 * admit several components unchecked, so GeoMap runs this itself.
 */
export function checkChildren(children: readonly unknown[] | undefined): string[] {
  const problems: string[] = [];
  const known = new Map(registered.map((r) => [r.component.name, r.kind]));
  let layers = 0;
  const ids = new Map<string, number>();
  for (const child of children ?? []) {
    const name = childTypeName(child);
    const kind = name ? known.get(name) : undefined;
    if (!kind) {
      problems.push(
        `${name ? `"${name}"` : "That value"} cannot go inside a map. A map holds only layers and controls${
          known.size ? ` (${[...known.keys()].join(", ")})` : ""
        }.`,
      );
    } else if (kind === "layer") {
      layers += 1;
      const id = childId(child);
      if (id !== undefined) ids.set(id, (ids.get(id) ?? 0) + 1);
    }
  }
  if (layers > MAX_LAYERS) problems.push(`A map holds at most ${MAX_LAYERS} layers, got ${layers}.`);
  for (const [id, n] of ids) {
    if (n > 1) problems.push(`Two layers share the id "${id}". Give each layer its own id.`);
  }
  return problems;
}

/**
 * Private stand-in that keeps the children union non-empty until the first real layer card
 * lands. It is never part of `geoComponents`, the contract or the prompt.
 */
export const GeoChildPlaceholder = defineComponent({
  name: "GeoChildPlaceholder",
  props: z.object({}),
  description: "Internal placeholder. Never use.",
  component: () => null,
});
