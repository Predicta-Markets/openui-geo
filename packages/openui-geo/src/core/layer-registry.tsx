import { createContext, useContext, useEffect, useRef, useSyncExternalStore } from "react";
import type * as maplibregl from "maplibre-gl";
import { computeStack, type LayerKind, type StackEntry, type StackItem } from "./layer-stack";
import type { LayerState } from "./layer-style";
import type { LayerProjectedMeta } from "./projected";
import type { PeriodSelection } from "./filter";

/** The shared props a schema sets on a layer. Null and undefined both mean absent. */
export interface LayerStyle {
  visible?: boolean;
  opacity?: number;
  minZoom?: number;
  maxZoom?: number;
  beforeLabels?: boolean;
}

/** Every shared layer prop, including the stack position. */
export interface LayerOptions extends LayerStyle {
  order?: number;
}

export interface LayerRegistration {
  id: string;
  kind: LayerKind;
  /** Explicit position in the shared stack; omit to follow child order. */
  order?: number;
  /** Shared props from the schema (visibility, opacity, zoom range, label band). */
  style?: LayerStyle;
  /**
   * Builds the layer from its effective state. For `maplibre` it returns a layer spec (or a
   * `{sources, layers}` bundle) for `map.addLayer`; for `deck` it returns a deck.gl layer, given
   * its `beforeId` so it sits under labels when needed.
   */
  create: (ctx: { beforeId: string | undefined } & LayerState) => unknown;
  /**
   * Changes whenever the layer's drawn content changes. GeoMap rebuilds the layer's sources and
   * layers only when this value changes; a stack move alone only reorders them. Layers without
   * it are rebuilt on every notification, as before.
   */
  version?: string;
  /** Legend metadata (for example a scale). Read with `useLayerMeta`; it never rebuilds the layer. */
  meta?: unknown;
}

export type LayerStatusValue = "loading" | "ready" | "error";

export interface LayerStatus {
  status: LayerStatusValue;
  /** Component name shown in the error card, for example `VectorLayer`. */
  component?: string;
  /** Dataset ID the layer reads, passed to the retry action. */
  dataset?: string;
  error?: { code: string; message: string; httpStatus?: number };
}

/** A user's own changes to one layer on this map (from LayerControl). They survive re-registration. */
export interface UserOverride {
  visible?: boolean;
  opacity?: number;
  /** Stack position set by a reorder. Set for every layer at once, so it stays consistent. */
  order?: number;
}

interface Stored extends StackEntry {
  create: LayerRegistration["create"];
  version?: string;
  style: LayerStyle;
}

export class LayerRegistry {
  private entries = new Map<string, Stored>();
  private overrides = new Map<string, UserOverride>();
  private listeners = new Set<() => void>();
  private seq = 0;
  private labels: string | undefined;
  private snapshot: readonly StackItem[] = [];
  private statusMap = new Map<string, LayerStatus>();
  private statusSnapshot: ReadonlyMap<string, LayerStatus> = new Map();
  private metaMap = new Map<string, unknown>();
  private metaSnapshot: ReadonlyMap<string, unknown> = new Map();
  /** The selected period per dataset, kept apart from user overrides. */
  private periods = new Map<string, PeriodSelection>();
  /** The map's scenario, set by a ScenarioControl. Undefined until one sets it. */
  private scenarioValue: string | undefined;

  /**
   * Stack places of layers unregistered in the current task, by ID. A component that swaps its
   * child (for example a VectorLayer that learns its dataset is a join output) unregisters and
   * registers the same ID in one React commit; it keeps its place instead of moving to the top.
   * Cleared on the next microtask, so a layer removed for good and added later still goes on top.
   */
  private released = new Map<string, number>();

  register(reg: LayerRegistration): () => void {
    const prev = this.entries.get(reg.id);
    const reused = this.released.get(reg.id);
    this.released.delete(reg.id);
    const stored: Stored = {
      id: reg.id,
      kind: reg.kind,
      order: reg.order,
      seq: prev?.seq ?? reused ?? this.seq++,
      create: reg.create,
      version: reg.version,
      style: reg.style ?? {},
    };
    this.entries.set(reg.id, stored);
    if (reg.meta === undefined) this.metaMap.delete(reg.id);
    else this.metaMap.set(reg.id, reg.meta);
    this.metaSnapshot = new Map(this.metaMap);
    this.changed();
    return () => {
      if (this.entries.get(reg.id) === stored) {
        this.entries.delete(reg.id);
        if (this.released.size === 0) queueMicrotask(() => this.released.clear());
        this.released.set(reg.id, stored.seq);
        this.statusMap.delete(reg.id);
        this.statusSnapshot = new Map(this.statusMap);
        this.metaMap.delete(reg.id);
        this.metaSnapshot = new Map(this.metaMap);
        this.changed();
      }
    };
  }

  /** Tells subscribers that something outside the registry changed (for example a new map style). */
  refresh(): void {
    this.changed();
  }

  /** The stored registration for an ID, or undefined when it is not registered. */
  entry(id: string): { kind: LayerKind; version: string | undefined } | undefined {
    const e = this.entries.get(id);
    return e && { kind: e.kind, version: e.version };
  }

  metas = (): ReadonlyMap<string, unknown> => this.metaSnapshot;

  /**
   * True when a visible layer on the map is projected (its meta says so) and has not failed. GeoMap
   * shows the Projected tag only then.
   */
  anyProjectedVisible = (): boolean => {
    for (const item of this.snapshot) {
      const meta = this.metaMap.get(item.id) as Partial<LayerProjectedMeta> | undefined;
      if (!meta?.projected) continue;
      if (this.statusMap.get(item.id)?.status === "error") continue;
      if (this.effective(item.id)?.visible) return true;
    }
    return false;
  };

  /**
   * Changes a registered layer's version, meta or shared props in place. Unlike re-registering,
   * this keeps the layer's place in the stack, so a version change does not move it to the top.
   */
  update(id: string, patch: { version?: string; meta?: unknown; style?: LayerStyle }): void {
    const e = this.entries.get(id);
    if (!e) return;
    e.version = patch.version;
    e.style = patch.style ?? {};
    if (patch.meta === undefined) this.metaMap.delete(id);
    else this.metaMap.set(id, patch.meta);
    this.metaSnapshot = new Map(this.metaMap);
    this.changed();
  }

  /** Report a layer's status. Same-valued reports are ignored so subscribers don't loop. */
  setStatus(id: string, next: LayerStatus): void {
    const prev = this.statusMap.get(id);
    if (
      prev &&
      prev.status === next.status &&
      prev.component === next.component &&
      prev.dataset === next.dataset &&
      prev.error?.code === next.error?.code &&
      prev.error?.message === next.error?.message
    )
      return;
    this.statusMap.set(id, next);
    this.statusSnapshot = new Map(this.statusMap);
    this.listeners.forEach((fn) => fn());
  }

  statuses = (): ReadonlyMap<string, LayerStatus> => this.statusSnapshot;

  /**
   * Ask subscribers to rebuild a registered layer whose inputs changed (for example new sizes or
   * a tooltip). The stack itself is unchanged, so the snapshot stays the same object.
   */
  invalidate(id: string): void {
    if (!this.entries.has(id)) return;
    this.listeners.forEach((fn) => fn());
  }

  stack(): readonly StackItem[] {
    return this.snapshot;
  }

  /** The effective state of a layer: schema props, overridden by the user. Undefined when unregistered. */
  effective(id: string): LayerState | undefined {
    const e = this.entries.get(id);
    if (!e) return undefined;
    const o = this.overrides.get(id);
    return {
      visible: o?.visible ?? e.style.visible ?? true,
      opacity: o?.opacity ?? e.style.opacity ?? 1,
      minZoom: e.style.minZoom,
      maxZoom: e.style.maxZoom,
    };
  }

  /** The period selected for a dataset (by TimeSlider), or undefined when none is set. */
  period(dataset: string): PeriodSelection | undefined {
    return this.periods.get(dataset);
  }

  /**
   * Sets or clears the period for a dataset. The stored object is the one returned from `period`,
   * so a subscriber reading it again gets the same reference until the period changes.
   * Layers apply it in place (see VectorLayer); this never rebuilds a layer.
   */
  setPeriod(dataset: string, next: PeriodSelection | undefined): void {
    const prev = this.periods.get(dataset);
    if (next === undefined) {
      if (!prev) return;
      this.periods.delete(dataset);
    } else {
      if (prev && prev.field === next.field && prev.value === next.value) return;
      this.periods.set(dataset, { field: next.field, value: next.value });
    }
    this.listeners.forEach((fn) => fn());
  }

  /** The user's own overrides for a layer, or undefined. */
  override(id: string): UserOverride | undefined {
    return this.overrides.get(id);
  }

  /** Sets the user's visibility or opacity for a layer. Changes nothing else. */
  setOverride(id: string, patch: { visible?: boolean; opacity?: number }): void {
    if (!this.entries.has(id)) return;
    this.overrides.set(id, { ...this.overrides.get(id), ...patch });
    this.changed();
  }

  /**
   * The index a layer would land on when moved to `index`, kept inside its band (the lower band
   * for `beforeLabels` layers, else the upper band). Returns the layer's own index when it cannot move.
   */
  clampMove(id: string, index: number): number {
    const stack = this.snapshot;
    const from = stack.findIndex((s) => s.id === id);
    if (from < 0) return -1;
    const lowerCount = stack.filter((s) => s.beforeLabels).length;
    const lo = stack[from]!.beforeLabels ? 0 : lowerCount;
    const hi = stack[from]!.beforeLabels ? lowerCount - 1 : stack.length - 1;
    return Math.min(hi, Math.max(lo, index));
  }

  /** Moves a layer to `index` within its band. The user's order then holds for the whole stack. */
  moveTo(id: string, index: number): void {
    const stack = this.snapshot;
    const from = stack.findIndex((s) => s.id === id);
    if (from < 0) return;
    const target = this.clampMove(id, index);
    if (target === from) return;
    const ids = stack.map((s) => s.id);
    ids.splice(from, 1);
    ids.splice(target, 0, id);
    ids.forEach((x, k) => this.overrides.set(x, { ...this.overrides.get(x), order: k }));
    this.changed();
  }

  /** The scenario the map shows, or undefined when no ScenarioControl has set one. */
  getScenario = (): string | undefined => this.scenarioValue;

  /** Sets the scenario. Projection layers that follow it are redrawn; other layers are untouched. */
  setScenario(value: string | undefined): void {
    if (this.scenarioValue === value) return;
    this.scenarioValue = value;
    this.changed();
  }

  /** The MapLibre layer id of the basemap's labels (its first symbol layer), or undefined. */
  labelsId(): string | undefined {
    return this.labels;
  }

  /** Sets where `beforeLabels` layers sit. GeoMap calls it on load and after every style load. */
  setLabelsId(id: string | undefined): void {
    if (this.labels === id) return;
    this.labels = id;
    this.changed();
  }

  /** Builds the layer with the given `beforeId` and state. */
  create(id: string, beforeId: string | undefined, state: LayerState): unknown {
    return this.entries.get(id)?.create({ beforeId, ...state });
  }

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  getSnapshot = (): readonly StackItem[] => this.snapshot;

  private changed(): void {
    const entries = [...this.entries.values()].map((e) => ({
      id: e.id,
      kind: e.kind,
      seq: e.seq,
      order: this.overrides.get(e.id)?.order ?? e.order,
      beforeLabels: e.style.beforeLabels,
    }));
    this.snapshot = computeStack(entries, this.labels);
    this.listeners.forEach((fn) => fn());
  }
}

export interface GeoMapContextValue {
  registry: LayerRegistry;
  /** The live MapLibre map, or null until it is created. */
  map: maplibregl.Map | null;
}

export const GeoMapContext = createContext<GeoMapContextValue | null>(null);

export function useGeoMapContext(): GeoMapContextValue {
  const ctx = useContext(GeoMapContext);
  if (!ctx) throw new Error("This component must be rendered inside a GeoMap");
  return ctx;
}

/** The scenario the map shows (set by a ScenarioControl), or undefined when none is set. */
export function useScenario(): string | undefined {
  const { registry } = useGeoMapContext();
  return useSyncExternalStore(registry.subscribe, registry.getScenario);
}

/** The current MapLibre map (null before it is created). */
export function useGeoMap(): maplibregl.Map | null {
  return useGeoMapContext().map;
}

/** The ordered layer stack, bottom to top. */
export function useGeoMapLayers(): readonly StackItem[] {
  const { registry } = useGeoMapContext();
  return useSyncExternalStore(registry.subscribe, registry.getSnapshot);
}

/** The period selected for a dataset, or undefined. Updates when a TimeSlider sets or clears it. */
export function usePeriod(dataset: string | null | undefined): PeriodSelection | undefined {
  const { registry } = useGeoMapContext();
  return useSyncExternalStore(registry.subscribe, () => (dataset ? registry.period(dataset) : undefined));
}

/** Layer statuses by layer id. */
export function useLayerStatuses(): ReadonlyMap<string, LayerStatus> {
  const { registry } = useGeoMapContext();
  return useSyncExternalStore(registry.subscribe, registry.statuses);
}

/** Report this layer's status to the enclosing GeoMap (drives loading and error cards). */
export function useReportLayerStatus(id: string, status: LayerStatus | undefined): void {
  const { registry } = useGeoMapContext();
  useEffect(() => {
    if (status) registry.setStatus(id, status);
  }, [registry, id, status?.status, status?.component, status?.dataset, status?.error?.code, status?.error?.message]);
}

/** The legend metadata a layer registered, or undefined. Updates when the layer re-registers. */
export function useLayerMeta<T = unknown>(id: string): T | undefined {
  const { registry } = useGeoMapContext();
  return useSyncExternalStore(registry.subscribe, () => registry.metas().get(id) as T | undefined);
}

/**
 * Register a layer with the enclosing GeoMap for as long as the caller is mounted. When any value
 * in `deps` changes, the map rebuilds the layer from the latest `create`. Changes to `version`,
 * `meta` or the shared `style` props update the layer in place (no re-registration).
 */
export function useRegisterLayer(reg: LayerRegistration, deps: readonly unknown[] = []): void {
  const { registry } = useGeoMapContext();
  const latest = useRef(reg);
  latest.current = reg;
  // Meta and style are compared by value, so a new object with the same content changes nothing.
  const metaKey = reg.meta === undefined ? "" : JSON.stringify(reg.meta);
  const styleKey = JSON.stringify(reg.style ?? {});
  useEffect(
    () =>
      registry.register({
        id: reg.id,
        kind: reg.kind,
        order: reg.order,
        version: latest.current.version,
        meta: latest.current.meta,
        style: latest.current.style,
        create: (ctx) => latest.current.create(ctx),
      }),
    [registry, reg.id, reg.kind, reg.order],
  );
  // Version, meta and style update in place (see `update`); the registration above is not torn down.
  useEffect(() => {
    registry.update(reg.id, {
      version: reg.version,
      meta: metaKey === "" ? undefined : latest.current.meta,
      style: latest.current.style,
    });
  }, [registry, reg.id, reg.version, metaKey, styleKey]);
  const mounted = useRef(false);
  useEffect(() => {
    // Registration already triggers a build; only later changes need an explicit rebuild.
    if (!mounted.current) {
      mounted.current = true;
      return;
    }
    registry.invalidate(reg.id);
  }, [registry, reg.id, ...deps]);
}
