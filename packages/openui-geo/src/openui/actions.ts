import { useTriggerAction } from "@openuidev/react-lang";
import { useCallback } from "react";
import type { GeoSelectParams } from "../core";

/**
 * Returns `onSelect(params)`, which sends the `geo.select` action to the host's agent.
 * The fields sit under `params` because react-lang rebuilds the action with only `type` and
 * `params`; a host reads `event.type === "geo.select"` and `event.params`.
 * Layers call it: pass the result to `useFeatureInteraction(dataset, onSelect)`.
 */
export function useGeoSelectAction(): (params: GeoSelectParams) => void {
  const triggerAction = useTriggerAction();
  return useCallback(
    (params: GeoSelectParams) => {
      void triggerAction(`Selected ${params.feature_id}`, undefined, { type: "geo.select", params });
    },
    [triggerAction],
  );
}
