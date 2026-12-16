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

interface Stored extends StackEntry {
  create: LayerRegistration["create"];
}

export class LayerRegistry {
  private entries = new Map<string, Stored>();
  private listeners = new Set<() => void>();
  private seq = 0;
  private snapshot: readonly StackItem[] = [];

  register(reg: LayerRegistration): () => void {
    const prev = this.entries.get(reg.id);
    const stored: Stored = { ...reg, seq: prev?.seq ?? this.seq++ };
    this.entries.set(reg.id, stored);
    this.changed();
    return () => {
      if (this.entries.get(reg.id) === stored) {
        this.entries.delete(reg.id);
        this.changed();
      }
    };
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

/** Register a layer with the enclosing GeoMap for as long as the caller is mounted. */
export function useRegisterLayer(reg: LayerRegistration): void {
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
}
