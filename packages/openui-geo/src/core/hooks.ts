import { useEffect, useState } from "react";
import type { BoundaryEntry, DatasetRecord, QueryResult, Row } from "./api-types";
import type { PointData } from "./arrow";
import { GeoError } from "./errors";
import { useReportLayerStatus } from "./layer-registry";
import {
  DEFAULT_HIGH_FIELD,
  DEFAULT_LOW_FIELD,
  DEFAULT_SCENARIO,
  readProjectionAreas,
  readProjectionPeriods,
  readProjectionRanges,
  type AreaRange,
  type AreaValues,
} from "./projection-adapter";
import type { PeriodFlag } from "./projected";
import { useGeoClient } from "./provider";
import { PERIODS_BRIEF_DETAIL, parsePeriods, type PeriodSet } from "./periods";
import { datasetRowsSql, queryKey, quoteIdent } from "./sql";
import type { GeoClient } from "./client";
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

/** The boundary catalog this key can see (`GET /v1/boundaries`), read once per endpoint. */
export function useBoundaries(): AsyncState<BoundaryEntry[]> {
  const client = useGeoClient();
  return useAsync(true, `${client.endpoint}|boundaries`, async () => (await client.listBoundaries()).boundaries);
}

/** One level of a levels layer: its boundary, its code column, and whether it is a roll-up. */
export interface LevelRowsLevel {
  id: string;
  codeField: string;
  /** True for every level but the finest: its values come from a roll-up of the finest dataset. */
  coarse: boolean;
}

export interface LevelRowsInput {
  /** The dataset at the finest level. */
  dataset: string;
  /** The finest boundary the dataset is keyed to. Every roll-up sums up from it. */
  from: string;
  /** Coarse to fine. */
  levels: LevelRowsLevel[];
  /** The column coloured by (a count for a roll-up). */
  column: string;
  /** The filter's column, if the layer has a filter; read per level so the filter can apply. */
  filterColumn?: string;
}

/**
 * The rows of every level of a levels layer, coarse to fine. A coarse level is first rolled up by
 * parent links (one POST per coarse level), then read as rows with `materialize: false`, so an
 * over-limit level is refused instead of written. The whole load is keyed on its input: a re-render
 * with the same input, or a zoom change, never repeats the roll-ups or the reads.
 */
export function useLevelRows(input: LevelRowsInput | null): AsyncState<Row[][]> {
  const client = useGeoClient();
  const key = input ? `${client.endpoint}|levelrows|${JSON.stringify(input)}` : "";
  return useAsync(!!input, key, () => loadLevelRows(client, input!));
}

async function loadLevelRows(client: GeoClient, input: LevelRowsInput): Promise<Row[][]> {
  const columns = [...new Set([input.column, ...(input.filterColumn ? [input.filterColumn] : [])])];
  return Promise.all(
    input.levels.map(async (level) => {
      let dataset = input.dataset;
      if (level.coarse) {
        const rolled = await client.rollup(level.id, { dataset: input.dataset, from: input.from, columns });
        dataset = rolled.dataset_id;
      }
      const select = [level.codeField, ...columns].map(quoteIdent).join(", ");
      return client.rows(`SELECT ${select} FROM ${dataset}`, [dataset], { materialize: false });
    }),
  );
}

/**
 * The periods of a projection for one scenario: one flag per period, from the projection's rows.
 * Pass null for anything that is not a projection, so no query is made.
 */
export function useProjectionPeriods(
  id: string | null | undefined,
  scenario: string = DEFAULT_SCENARIO,
): AsyncState<PeriodFlag[]> {
  const client = useGeoClient();
  return useAsync(!!id, `${client.endpoint}|periods|${id}|${scenario}`, () =>
    readProjectionPeriods(client, id as string, scenario),
  );
}

/** The values of two periods for every area of a projection (see projection-adapter.ts). */
export function useProjectionAreas(
  input: { dataset: string; scenario?: string; baseline: number; shown: number } | null,
): AsyncState<Map<string, AreaValues>> {
  const client = useGeoClient();
  const key = input
    ? `${client.endpoint}|areas|${input.dataset}|${input.scenario ?? DEFAULT_SCENARIO}|${input.baseline}|${input.shown}`
    : "";
  return useAsync(!!input, key, () => readProjectionAreas(client, input!));
}

/** The value and low and high bounds of every area for one period of a projection (see projection-adapter.ts). */
export function useProjectionRanges(
  input: { dataset: string; scenario?: string; period: number; lowField?: string; highField?: string } | null,
): AsyncState<Map<string, AreaRange>> {
  const client = useGeoClient();
  const key = input
    ? `${client.endpoint}|ranges|${input.dataset}|${input.scenario ?? DEFAULT_SCENARIO}|${input.period}|${input.lowField ?? DEFAULT_LOW_FIELD}|${input.highField ?? DEFAULT_HIGH_FIELD}`
    : "";
  return useAsync(!!input, key, () => readProjectionRanges(client, input!));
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

/** Rows for a table: a dataset (built into SQL by `datasetRowsSql`) or SQL as written. */
export type RowsSource =
  | {
      dataset: string;
      columns: readonly string[];
      sortBy?: string;
      idField?: string;
      limit: number;
    }
  | { query: string; datasets?: readonly string[]; limit: number };

export function useRows(source: RowsSource | null): AsyncState<Row[]> {
  const client = useGeoClient();
  const key = source ? JSON.stringify(source) : "";
  return useAsync(!!source, `${client.endpoint}|rows|${key}`, async () => {
    const s = source as RowsSource;
    if ("query" in s) return client.rows(s.query, [...(s.datasets ?? [])], { limit: s.limit });
    let sql: string;
    try {
      sql = datasetRowsSql(s);
    } catch (e) {
      // Rejected before any request: a readable error, never a network call.
      throw new GeoError("query_rejected", (e as Error).message);
    }
    return client.rows(sql, [s.dataset], { limit: s.limit });
  });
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
