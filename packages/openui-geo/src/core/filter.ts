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

/** Matches no feature: the empty highlight. */
export const NO_MATCH: unknown[] = ["==", 1, 0];

/** The highlight filter: the features whose `pcode` is `pcode`, or none when it is undefined. */
export function highlightFilter(pcode: string | number | undefined): unknown[] {
  return pcode === undefined ? NO_MATCH : ["==", ["get", "pcode"], pcode];
}
