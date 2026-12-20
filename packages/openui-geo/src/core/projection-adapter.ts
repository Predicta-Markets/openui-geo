// The only file that knows OUG-16's projection contract: the projection's rows (`feature_id`,
// `period`, `scenario`, `value`, `is_projected`) and the `geometry_ref` on its record. Everything
// else reads projections through here. Rows are read with one read-only query through client.query,
// so the server's guard and limits apply (rule 3). `low` and `high` are not read.
import type { DatasetRecord, QueryResult } from "./api-types";
import type { GeoClient } from "./client";
import { GeoError } from "./errors";
import type { PeriodFlag } from "./projected";

/** A projection ID is also its table name: `proj_` then lowercase letters, digits and underscores. */
export const PROJECTION_ID = /^proj_[a-z0-9_]+$/;
export const DEFAULT_SCENARIO = "baseline";
const SCENARIO_MAX = 64;

/** The boundary set a projection joins to, and the columns read from it. */
export interface GeometryRef {
  /** Boundary dataset ID, served as vector tiles. */
  dataset: string;
  /** Boundary column the projection's `feature_id` matches. */
  key: string;
  /** Boundary column used for area labels. */
  label: string;
}

/** Defaults for a boundary set that names only its ID: the columns the Nairobi wards fixture carries. */
const DEFAULT_KEY = "pcode";
const DEFAULT_LABEL = "ward_name";

/** The values one area has for the baseline and the shown period. */
export interface AreaValues {
  baseline?: number;
  shown?: number;
}

export function checkProjectionId(id: string): void {
  if (!PROJECTION_ID.test(id)) {
    throw new GeoError("query_rejected", `"${id}" is not a projection ID. Projection IDs look like proj_wards_2030.`);
  }
}

/** The scenario as it goes into SQL: 1 to 64 characters, with quotes doubled. */
export function checkScenario(scenario: string): string {
  if (scenario.length < 1 || scenario.length > SCENARIO_MAX) {
    throw new GeoError("query_rejected", `A scenario name has 1 to ${SCENARIO_MAX} characters.`);
  }
  return scenario.replace(/'/g, "''");
}

/** A period must be a whole number (a year, for example). */
export function checkPeriod(period: number): number {
  if (!Number.isInteger(period)) throw new GeoError("query_rejected", `"${period}" is not a whole-number period.`);
  return period;
}

/** One row per period: whether the period is projected, for one scenario. */
export function projectionPeriodsSql(id: string, scenario: string = DEFAULT_SCENARIO): string {
  checkProjectionId(id);
  return `SELECT period, is_projected FROM ${id} WHERE scenario = '${checkScenario(scenario)}' GROUP BY period, is_projected ORDER BY period`;
}

/** Two periods' values for every area of one scenario. The adapter pivots them per feature. */
export function projectionAreasSql(input: {
  dataset: string;
  scenario?: string;
  periods: readonly [number, number];
}): string {
  checkProjectionId(input.dataset);
  const scenario = checkScenario(input.scenario ?? DEFAULT_SCENARIO);
  // Periods are quoted: the fixture stores period as text, and DuckDB casts a quoted literal to
  // either a text or an integer column. The values are checked as whole numbers first.
  const [a, b] = input.periods.map((p) => `'${checkPeriod(p)}'`);
  return `SELECT feature_id, period, value, is_projected FROM ${input.dataset} WHERE scenario = '${scenario}' AND period IN (${a}, ${b})`;
}

function columnsOf(result: QueryResult, names: readonly string[]): { numRows: number; cols: Record<string, ArrayLike<unknown>> } {
  if (!("columns" in result)) {
    throw new GeoError("invalid_response", "The projection came back as JSON, not as columns.");
  }
  const cols: Record<string, ArrayLike<unknown>> = {};
  for (const name of names) {
    const col = result.columns[name];
    if (!col) throw new GeoError("invalid_response", `The projection rows have no "${name}" column.`);
    cols[name] = col;
  }
  return { numRows: result.numRows, cols };
}

/** Period flags from the periods query. A period that appears twice is projected if any row says so. */
export function periodFlags(result: QueryResult): PeriodFlag[] {
  const { numRows, cols } = columnsOf(result, ["period", "is_projected"]);
  const byPeriod = new Map<number, boolean>();
  for (let i = 0; i < numRows; i++) {
    const period = Number(cols.period![i]);
    const flag = cols.is_projected![i] === true || cols.is_projected![i] === 1;
    byPeriod.set(period, (byPeriod.get(period) ?? false) || flag);
  }
  return [...byPeriod]
    .map(([period, is_projected]) => ({ period, is_projected }))
    .sort((x, y) => x.period - y.period);
}

/** Values per area for the two periods, from the areas query. */
export function pivotAreas(result: QueryResult, baseline: number, shown: number): Map<string, AreaValues> {
  const { numRows, cols } = columnsOf(result, ["feature_id", "period", "value"]);
  const out = new Map<string, AreaValues>();
  for (let i = 0; i < numRows; i++) {
    const id = String(cols.feature_id![i]);
    const period = Number(cols.period![i]);
    const raw = cols.value![i];
    if (raw === null || raw === undefined) continue;
    const value = Number(raw);
    if (!Number.isFinite(value)) continue;
    const entry = out.get(id) ?? {};
    if (period === baseline) entry.baseline = value;
    if (period === shown) entry.shown = value;
    out.set(id, entry);
  }
  return out;
}

/** Reads the periods of one projection and scenario (the default is baseline). */
export async function readProjectionPeriods(
  client: GeoClient,
  id: string,
  scenario: string = DEFAULT_SCENARIO,
): Promise<PeriodFlag[]> {
  const result = await client.query(projectionPeriodsSql(id, scenario), [id]);
  return periodFlags(result);
}

/** Reads the values of two periods for every area of one projection and scenario. */
export async function readProjectionAreas(
  client: GeoClient,
  input: { dataset: string; scenario?: string; baseline: number; shown: number },
): Promise<Map<string, AreaValues>> {
  const sql = projectionAreasSql({
    dataset: input.dataset,
    scenario: input.scenario,
    periods: [input.baseline, input.shown],
  });
  const result = await client.query(sql, [input.dataset]);
  return pivotAreas(result, input.baseline, input.shown);
}

/**
 * The boundary set a projection joins to, from its record. `geometry_ref` is a boundary dataset ID,
 * or an object `{ dataset, code_field?, name_field? }`. Until OUG-16 fixes the shape, this is the
 * one place that reads it.
 */
export function geometryRefOf(record: DatasetRecord): GeometryRef {
  const ref = record.geometry_ref;
  if (typeof ref === "string" && ref.length > 0) {
    return { dataset: ref, key: DEFAULT_KEY, label: DEFAULT_LABEL };
  }
  if (ref && typeof ref === "object") {
    const r = ref as Record<string, unknown>;
    if (typeof r.dataset === "string" && r.dataset.length > 0) {
      return {
        dataset: r.dataset,
        key: typeof r.code_field === "string" && r.code_field ? r.code_field : DEFAULT_KEY,
        label: typeof r.name_field === "string" && r.name_field ? r.name_field : DEFAULT_LABEL,
      };
    }
  }
  throw new GeoError("invalid_response", "This projection names no boundary set (geometry_ref).");
}
