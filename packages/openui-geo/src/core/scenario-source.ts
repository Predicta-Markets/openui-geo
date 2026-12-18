// The one place that turns a scenario or period into a map filter. It depends on OUG-16's contract:
// projection tiles carry a `scenario` column (a string: `baseline`, `low`, `high` or a named
// scenario) and a `period` column (a date, or a four-digit year). When OUG-16 selects a scenario by
// a layer prop instead of a column, only this file changes. Nothing else knows the column names.
// The result is a MapLibre expression built from literal values only: no SQL, no geometry.

/** A scenario or period, as a layer config gives it. Both are optional. */
export interface ScenarioSelection {
  scenario?: string | null;
  period?: string | null;
}

/** A filter the layer adds on top of its own `filter`, and the columns it reads. */
export interface ScenarioFilter {
  /** One MapLibre `all` expression over literal values. */
  expression: unknown[];
  /** The tile columns the expression reads (`scenario` and/or `period`). */
  columns: string[];
}

const YEAR = /^\d{4}$/;
const DATE = /^\d{4}-\d{2}-\d{2}$/;

/**
 * The value a `period` compares as. A four-digit year is a number (the tiles store it as one); a
 * date stays an ISO string. Anything else is rejected rather than matched loosely.
 */
export function periodValue(period: string): number | string {
  if (YEAR.test(period)) return Number(period);
  if (DATE.test(period)) return period;
  throw new TypeError(`Period "${period}" is not a four-digit year or an ISO date`);
}

/**
 * The filter for one side of a comparison or one scenario control. Undefined when neither
 * `scenario` nor `period` is set, so a layer without them draws every row as before.
 */
export function scenarioFilter(selection: ScenarioSelection): ScenarioFilter | undefined {
  const conditions: unknown[] = [];
  const columns: string[] = [];
  if (selection.scenario !== undefined && selection.scenario !== null) {
    conditions.push(["==", ["get", "scenario"], selection.scenario]);
    columns.push("scenario");
  }
  if (selection.period !== undefined && selection.period !== null) {
    conditions.push(["==", ["get", "period"], periodValue(selection.period)]);
    columns.push("period");
  }
  if (conditions.length === 0) return undefined;
  return { expression: ["all", ...conditions], columns };
}
