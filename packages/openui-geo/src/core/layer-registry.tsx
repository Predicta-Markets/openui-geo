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
}

export class LayerRegistry {
  private entries = new Map<string, Stored>();
  private listeners = new Set<() => void>();
  private seq = 0;
  private snapshot: readonly StackItem[] = [];
  private statusMap = new Map<string, LayerStatus>();
  private statusSnapshot: ReadonlyMap<string, LayerStatus> = new Map();

  register(reg: LayerRegistration): () => void {
    const prev = this.entries.get(reg.id);
    const stored: Stored = { ...reg, seq: prev?.seq ?? this.seq++ };
    this.entries.set(reg.id, stored);
    this.changed();
    return () => {
      if (this.entries.get(reg.id) === stored) {
        this.entries.delete(reg.id);
        this.statusMap.delete(reg.id);
        this.statusSnapshot = new Map(this.statusMap);
        this.changed();
      }
    };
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

/**
 * Register a layer with the enclosing GeoMap for as long as the caller is mounted. When any value
 * in `deps` changes, the map rebuilds the layer from the latest `create`.
 */
export function useRegisterLayer(reg: LayerRegistration, deps: readonly unknown[] = []): void {
  const { registry } = useGeoMapContext();
  const latest = useRef(reg);
  latest.current = reg;
  useEffect(
    () =>
      registry.register({
        id: reg.id,
        kind: reg.kind,
        order: reg.order,
        create: (ctx) => latest.current.create(ctx),
      }),
    [registry, reg.id, reg.kind, reg.order],
  );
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
