import { createContext, createElement, useCallback, useContext, useRef, useState, useSyncExternalStore, type ReactNode } from "react";

/** The payload of a feature click. `period` and `scenario` are absent until their controls exist. */
export interface GeoSelectParams {
  dataset: string;
  feature_id: string;
  period?: string;
  scenario?: string;
}

export interface SelectExtra {
  period?: string;
  scenario?: string;
}

interface Hovered {
  dataset: string;
  featureId: string;
}

/** Hover state for one answer. Nothing is shared across answers. */
class InteractionStore {
  private hovered: Hovered | null = null;
  private listeners = new Set<() => void>();

  getHovered = (): Hovered | null => this.hovered;

  setHovered = (next: Hovered | null): void => {
    if (next?.dataset === this.hovered?.dataset && next?.featureId === this.hovered?.featureId) return;
    this.hovered = next;
    this.listeners.forEach((l) => l());
  };

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };
}

const AnswerContext = createContext<InteractionStore | null>(null);

/**
 * Wrap each answer's Renderer in this. Components inside one answer link their hover state by
 * dataset and feature id; two answers never link to each other. Without it, a component
 * highlights only itself (and `select` still works).
 */
export function GeoAnswer({ children }: { children?: ReactNode }) {
  const [store] = useState(() => new InteractionStore());
  return createElement(AnswerContext.Provider, { value: store }, children);
}

/**
 * Hover and select for one dataset in the enclosing answer. `onSelect` receives the
 * `geo.select` params (the caller decides how to send them; core never calls a model).
 */
export function useFeatureInteraction(dataset: string, onSelect?: (params: GeoSelectParams) => void) {
  const scoped = useContext(AnswerContext);
  // Outside a GeoAnswer the component gets its own store, so it links to nothing else.
  const own = useRef<InteractionStore | null>(null);
  if (!scoped && !own.current) own.current = new InteractionStore();
  const store = (scoped ?? own.current) as InteractionStore;

  const hovered = useSyncExternalStore(store.subscribe, store.getHovered, store.getHovered);
  const hoveredId = hovered && hovered.dataset === dataset ? hovered.featureId : null;

  const setHovered = useCallback(
    (featureId: string | null) => {
      if (featureId !== null) store.setHovered({ dataset, featureId });
      else if (store.getHovered()?.dataset === dataset) store.setHovered(null);
    },
    [store, dataset],
  );

  const select = useCallback(
    (featureId: string, extra: SelectExtra = {}) => {
      const params: GeoSelectParams = { dataset, feature_id: featureId };
      if (extra.period !== undefined) params.period = extra.period;
      if (extra.scenario !== undefined) params.scenario = extra.scenario;
      onSelect?.(params);
    },
    [dataset, onSelect],
  );

  return { hoveredId, setHovered, select };
}
