import { useEffect, useState } from "react";
import type { DatasetRecord, QueryResult } from "./api-types";
import type { PointData } from "./arrow";
import { GeoError } from "./errors";
import { useReportLayerStatus } from "./layer-registry";
import { useGeoClient } from "./provider";
import { PERIODS_BRIEF_DETAIL, parsePeriods, type PeriodSet } from "./periods";
import { queryKey } from "./sql";
import { tileJsonQuery, type RasterTileJsonParams, type TileJson } from "./tilejson";

export type Status = "idle" | "loading" | "success" | "error";
export interface AsyncState<T> {
  data: T | undefined;
  error: GeoError | undefined;
  status: Status;
}

function useAsync<T>(enabled: boolean, key: string, load: () => Promise<T>): AsyncState<T> {
  const [state, setState] = useState<AsyncState<T> & { key: string }>({
    data: undefined,
    error: undefined,
    status: "idle",
    key,
  });
  useEffect(() => {
    if (!enabled) {
      setState({ data: undefined, error: undefined, status: "idle", key });
      return;
    }
    let live = true;
    setState({ data: undefined, error: undefined, status: "loading", key });
    load().then(
      (data) => live && setState({ data, error: undefined, status: "success", key }),
      (e) =>
        live &&
        setState({
          data: undefined,
          error: e instanceof GeoError ? e : new GeoError("network", String(e?.message ?? e)),
          status: "error",
          key,
        }),
    );
    return () => {
      live = false;
    };
  }, [enabled, key]);
  // Never show the previous key's result for a new key.
  return state.key === key ? state : { data: undefined, error: undefined, status: enabled ? "loading" : "idle" };
}

export function useDataset(id: string | null | undefined): AsyncState<DatasetRecord> {
  const client = useGeoClient();
  return useAsync(!!id, `${client.endpoint}|${id}`, () => client.getDataset(id as string));
}

/**
 * The TileJSON for a vector or raster dataset, by dataset ID. Raster params are part of the key,
 * so a change of colormap, range or expression loads the new TileJSON and never shows the old one.
 */
export function useTileJson(id: string | null | undefined, params?: RasterTileJsonParams): AsyncState<TileJson> {
  const client = useGeoClient();
  return useAsync(!!id, `${client.endpoint}|tilejson|${id}|${tileJsonQuery(params)}`, () =>
    client.getTileJson(id as string, params),
  );
}

/**
 * The periods of a dataset, read once from its brief (the client caches the brief per dataset).
 * Throws a GeoError into the state when the brief has no periods in a known shape.
 */
export function usePeriods(id: string | null | undefined): AsyncState<PeriodSet> {
  const client = useGeoClient();
  return useAsync(!!id, `${client.endpoint}|periods|${id}`, async () =>
    parsePeriods(await client.getBrief(id as string, PERIODS_BRIEF_DETAIL)),
  );
}

export function useQuery(
  sql: string | null | undefined,
  datasets: readonly string[],
): AsyncState<QueryResult> {
  const client = useGeoClient();
  return useAsync(!!sql, `${client.endpoint}|${queryKey(sql ?? "", datasets)}`, () =>
    client.query(sql as string, [...datasets]),
  );
}

/**
 * Point query for PointLayer: decoded WKB points and the listed numeric columns (see `decodePoints`).
 * `datasets` is undefined for a raw query, so the server resolves names from the SQL.
 */
export function usePointQuery(
  sql: string | null | undefined,
  datasets: readonly string[] | undefined,
  numericColumns: readonly string[] = [],
): AsyncState<PointData> {
  const client = useGeoClient();
  const cols = [...new Set(numericColumns)].sort();
  return useAsync(
    !!sql,
    `${client.endpoint}|points|${queryKey(sql ?? "", datasets ?? [])}|${cols.join(",")}`,
    () => client.queryPoints(sql as string, datasets ? [...datasets] : undefined, { numericColumns: cols }),
  );
}

/**
 * Load a layer's dataset (by ID) and report loading, ready or error to the enclosing GeoMap,
 * which shows the loading card and the inline error card. Layers call this once.
 */
export function useLayerData(
  layerId: string,
  component: string,
  dataset: string | null | undefined,
): AsyncState<DatasetRecord> {
  const state = useDataset(dataset);
  const status =
    state.status === "error"
      ? ({
          status: "error",
          component,
          dataset: dataset ?? undefined,
          error: { code: state.error!.code, message: state.error!.message, httpStatus: state.error!.status },
        } as const)
      : state.status === "success"
        ? ({ status: "ready", component, dataset: dataset ?? undefined } as const)
        : ({ status: "loading", component, dataset: dataset ?? undefined } as const);
  useReportLayerStatus(layerId, status);
  return state;
}
