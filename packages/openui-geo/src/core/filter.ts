// VectorLayer's simple filter, turned into a MapLibre filter expression. Never SQL: the input
// is a column, an operator and literal values, and each op maps to one fixed expression.

export type FilterOp = "eq" | "ne" | "lt" | "lte" | "gt" | "gte" | "in";

export interface VectorFilter {
  column: string;
  op: FilterOp;
  value: string | number | boolean | (string | number)[];
}

const COMPARE: Record<Exclude<FilterOp, "in">, string> = {
  eq: "==",
  ne: "!=",
  lt: "<",
  lte: "<=",
  gt: ">",
  gte: ">=",
};

/** A MapLibre filter expression for one condition. The `in` op uses a `match` on the list. */
export function filterExpression(f: VectorFilter): unknown[] {
  const value = f.value;
  if (f.op === "in") {
    if (!Array.isArray(value)) throw new TypeError("`in` takes a list of values");
    // MapLibre's `match` rejects repeated labels; drop repeats so a duplicate never reaches addLayer.
    return ["match", ["get", f.column], [...new Set(value)], true, false];
  }
  if (Array.isArray(value)) throw new TypeError(`\`${f.op}\` takes one value`);
  return [COMPARE[f.op], ["get", f.column], value];
}

/**
 * Matches no feature: the empty highlight. The literal makes MapLibre read it as an expression;
 * a bare `["==", 1, 0]` is taken for the legacy `[op, key, value]` form and logs "string expected".
 */
export const NO_MATCH: unknown[] = ["==", ["literal", 1], 0];

/** The highlight filter: the features whose `pcode` is `pcode`, or none when it is undefined. */
export function highlightFilter(pcode: string | number | undefined): unknown[] {
  return pcode === undefined ? NO_MATCH : ["==", ["get", "pcode"], pcode];
}

/** A selected period: the column the tiles carry the period in, and its canonical value. */
export interface PeriodSelection {
  field: string;
  value: string;
}

/**
 * The features whose period column equals the selected period. `to-string` makes a year stored
 * as an integer or a string match the canonical "2019", and an ISO date stored as a string match
 * as it is. MVT has no date type, so the tile value is always a number or a string.
 */
export function periodExpression(field: string, value: string): unknown[] {
  return ["==", ["to-string", ["get", field]], value];
}

/** Joins a period condition with another filter. With no period, the filter is unchanged. */
export function withPeriod(period: PeriodSelection | undefined, filter: unknown[] | undefined): unknown[] | undefined {
  if (!period) return filter;
  const p = periodExpression(period.field, period.value);
  return filter ? ["all", p, filter] : p;
}
