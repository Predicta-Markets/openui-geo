import { createContext, useContext, useEffect, useRef, useSyncExternalStore } from "react";
import type * as maplibregl from "maplibre-gl";
import { computeStack, type LayerKind, type StackEntry, type StackItem } from "./layer-stack";

export interface LayerRegistration {
  id: string;
  kind: LayerKind;
  /** Explicit position in the shared stack; omit to follow child order. */
  order?: number;
  /**
   * Builds the layer. For `maplibre` it returns a layer spec for `map.addLayer`;
   * for `deck` it returns a deck.gl layer (given its `beforeId` so it sits under labels).
   */
  create: (ctx: { beforeId: string | undefined }) => unknown;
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

interface Stored extends StackEntry {
  create: LayerRegistration["create"];
  version?: string;
}

export class LayerRegistry {
  private entries = new Map<string, Stored>();
  private listeners = new Set<() => void>();
  private seq = 0;
  private snapshot: readonly StackItem[] = [];
  private statusMap = new Map<string, LayerStatus>();
  private statusSnapshot: ReadonlyMap<string, LayerStatus> = new Map();
  private metaMap = new Map<string, unknown>();
  private metaSnapshot: ReadonlyMap<string, unknown> = new Map();

  register(reg: LayerRegistration): () => void {
    const prev = this.entries.get(reg.id);
    const stored: Stored = { ...reg, seq: prev?.seq ?? this.seq++ };
    this.entries.set(reg.id, stored);
    if (reg.meta === undefined) this.metaMap.delete(reg.id);
    else this.metaMap.set(reg.id, reg.meta);
    this.metaSnapshot = new Map(this.metaMap);
    this.changed();
    return () => {
      if (this.entries.get(reg.id) === stored) {
        this.entries.delete(reg.id);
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
   * Changes a registered layer's version or meta in place. Unlike re-registering, this keeps the
   * layer's place in the stack, so a version change does not move it to the top.
   */
  update(id: string, patch: { version?: string; meta?: unknown }): void {
    const e = this.entries.get(id);
    if (!e) return;
    e.version = patch.version;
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

  /** Builds the layer: a MapLibre layer spec, a `{sources, layers}` bundle, or a deck layer. */
  create(id: string, beforeId: string | undefined): unknown {
    return this.entries.get(id)?.create({ beforeId });
  }

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  getSnapshot = (): readonly StackItem[] => this.snapshot;

  private changed(): void {
    this.snapshot = computeStack([...this.entries.values()]);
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

/** The current MapLibre map (null before it is created). */
export function useGeoMap(): maplibregl.Map | null {
  return useGeoMapContext().map;
}

/** The ordered layer stack, bottom to top. */
export function useGeoMapLayers(): readonly StackItem[] {
  const { registry } = useGeoMapContext();
  return useSyncExternalStore(registry.subscribe, registry.getSnapshot);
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
 * in `deps` changes, the map rebuilds the layer from the latest `create`.
 */
export function useRegisterLayer(reg: LayerRegistration, deps: readonly unknown[] = []): void {
  const { registry } = useGeoMapContext();
  const latest = useRef(reg);
  latest.current = reg;
  // Meta is compared by value, so a new object with the same content changes nothing.
  const metaKey = reg.meta === undefined ? "" : JSON.stringify(reg.meta);
  useEffect(
    () =>
      registry.register({
        id: reg.id,
        kind: reg.kind,
        order: reg.order,
        version: latest.current.version,
        meta: latest.current.meta,
        create: (ctx) => latest.current.create(ctx),
      }),
    [registry, reg.id, reg.kind, reg.order],
  );
  // Version and meta update in place (see `update`); the registration above is not torn down.
  useEffect(() => {
    registry.update(reg.id, { version: reg.version, meta: metaKey === "" ? undefined : latest.current.meta });
  }, [registry, reg.id, reg.version, metaKey]);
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
