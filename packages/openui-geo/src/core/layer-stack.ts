// Pure ordering logic for the one stack that MapLibre and deck layers share.
export type LayerKind = "maplibre" | "deck";

export interface StackEntry {
  id: string;
  kind: LayerKind;
  /** Explicit position. Entries without it follow registration (child) order. */
  order?: number;
  /** Registration sequence, assigned by the registry. */
  seq: number;
  /** Draw under the basemap's labels. Such entries form the lower band. */
  beforeLabels?: boolean;
}

export interface StackItem {
  id: string;
  kind: LayerKind;
  /**
   * The MapLibre layer this one is drawn under, or undefined for the top. For a lower-band entry
   * this is the next MapLibre layer above it in the lower band, else the basemap's labels.
   */
  beforeId: string | undefined;
  /** True for the lower band (drawn under the basemap labels). */
  beforeLabels: boolean;
}

const byPosition = (a: StackEntry, b: StackEntry) =>
  (a.order ?? a.seq) - (b.order ?? b.seq) || a.seq - b.seq;

/**
 * Sort entries bottom to top and split them into two bands. The lower band holds every
 * `beforeLabels` entry and the upper band every other entry, so no `order` can lift a lower entry
 * above an upper one. Within a band, `order` (else registration sequence) sets the position.
 *
 * `labelsId` is the basemap's first symbol layer. The topmost lower-band entry is drawn under it;
 * when it is undefined, that entry gets no `beforeId` and GeoMap resolves it.
 */
export function computeStack(entries: readonly StackEntry[], labelsId?: string): StackItem[] {
  const lower = entries.filter((e) => e.beforeLabels).sort(byPosition);
  const upper = entries.filter((e) => !e.beforeLabels).sort(byPosition);
  // The next MapLibre entry above `i` in one band, if there is one.
  const aboveIn = (band: readonly StackEntry[], i: number) => band.slice(i + 1).find((e) => e.kind === "maplibre")?.id;
  return [
    ...lower.map((e, i) => ({ id: e.id, kind: e.kind, beforeLabels: true, beforeId: aboveIn(lower, i) ?? labelsId })),
    ...upper.map((e, i) => ({ id: e.id, kind: e.kind, beforeLabels: false, beforeId: aboveIn(upper, i) })),
  ];
}
