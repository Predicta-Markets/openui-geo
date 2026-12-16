// Pure ordering logic for the one stack that MapLibre and deck layers share.
export type LayerKind = "maplibre" | "deck";

export interface StackEntry {
  id: string;
  kind: LayerKind;
  /** Explicit position. Entries without it follow registration (child) order. */
  order?: number;
  /** Registration sequence, assigned by the registry. */
  seq: number;
}

export interface StackItem {
  id: string;
  kind: LayerKind;
  /** The MapLibre layer this one is drawn under, or undefined for the top. */
  beforeId: string | undefined;
}

/**
 * Sort entries bottom to top: by `order` when set, else by registration sequence
 * (an entry without `order` uses its sequence number as its position).
 * Then each entry's `beforeId` is the next MapLibre layer above it.
 */
export function computeStack(entries: readonly StackEntry[]): StackItem[] {
  const sorted = [...entries].sort(
    (a, b) => (a.order ?? a.seq) - (b.order ?? b.seq) || a.seq - b.seq,
  );
  return sorted.map((entry, i) => {
    const above = sorted.slice(i + 1).find((e) => e.kind === "maplibre");
    return { id: entry.id, kind: entry.kind, beforeId: above?.id };
  });
}
