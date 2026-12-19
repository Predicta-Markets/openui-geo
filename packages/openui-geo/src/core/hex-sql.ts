// The aggregation SQL for HexLayer (OUG-21). The client builds it from validated props; geo-server
// runs it through the guard. Only aggregated rows (one per H3 cell) come back, never the points.
import { GeoError } from "./errors";
import { DATASET_ID, normaliseSql } from "./sql";

export const HEX_RESOLUTION_MIN = 4;
export const HEX_RESOLUTION_MAX = 10;
export const HEX_RESOLUTION_DEFAULT = 8;
export const HEX_AGGREGATIONS = ["count", "sum", "mean", "max"] as const;
export type HexAggregation = (typeof HEX_AGGREGATIONS)[number];

export interface HexSqlInput {
  /** Dataset ID of a file dataset with a WGS84 `geometry` point column. Use this or `query`. */
  dataset?: string;
  /** Read-only SELECT that returns a `geometry` point column. Use this or `dataset`. */
  query?: string;
  resolution?: number;
  /** Column to aggregate, or `count` (rows). Not needed for `count`. */
  metric?: string;
  aggregation?: HexAggregation;
}

export interface HexSql {
  sql: string;
  /** Dataset IDs the SQL reads. Undefined for a raw query, so the server resolves names from the SQL. */
  datasets: string[] | undefined;
}

/** Quote a column name as one SQL identifier: double quotes, with embedded quotes doubled. */
export function quoteMetric(name: string): string {
  return `"${name.replace(/"/g, '""')}"`;
}

/**
 * Builds the H3 aggregation for HexLayer. Rejects bad props before any request is made.
 * Shape: SELECT h3 cell AS h3, agg AS value FROM <source> GROUP BY 1, where agg is count(*) or
 * CAST(sum|avg|max(metric) AS DOUBLE), and <source> is the
 * dataset table or the query as a subquery (trailing semicolons and whitespace stripped first).
 */
export function hexSql(input: HexSqlInput): HexSql {
  const { dataset, query } = input;
  if ((dataset === undefined) === (query === undefined)) {
    throw new GeoError("invalid_props", "HexLayer needs exactly one of dataset or query");
  }
  const resolution = input.resolution ?? HEX_RESOLUTION_DEFAULT;
  if (!Number.isInteger(resolution) || resolution < HEX_RESOLUTION_MIN || resolution > HEX_RESOLUTION_MAX) {
    throw new GeoError("invalid_props", `resolution must be a whole number from ${HEX_RESOLUTION_MIN} to ${HEX_RESOLUTION_MAX}`);
  }
  const aggregation = input.aggregation ?? "count";
  if (!(HEX_AGGREGATIONS as readonly string[]).includes(aggregation)) {
    throw new GeoError("invalid_props", `aggregation must be one of ${HEX_AGGREGATIONS.join(", ")}`);
  }
  const metric = input.metric ?? "count";

  let agg: string;
  if (aggregation === "count") {
    agg = "count(*)";
  } else {
    if (metric === "count" || metric.trim() === "") {
      throw new GeoError("invalid_props", `aggregation ${aggregation} needs a metric column`);
    }
    const fn = aggregation === "mean" ? "avg" : aggregation;
    // DuckDB's sum of an integer column is HUGEINT and a DECIMAL column stays DECIMAL; both reach
    // Arrow as Decimal128, which the browser cannot read as one number per row. DOUBLE always can.
    agg = `CAST(${fn}(${quoteMetric(metric)}) AS DOUBLE)`;
  }

  let from: string;
  let datasets: string[] | undefined;
  if (dataset !== undefined) {
    if (!DATASET_ID.test(dataset)) {
      throw new GeoError("query_rejected", `"${dataset}" is not a dataset ID. Dataset IDs look like ds_stages_sample.`);
    }
    from = dataset;
    datasets = [dataset];
  } else {
    const inner = normaliseSql(query as string);
    if (inner === "") throw new GeoError("query_rejected", "The query is empty.");
    from = `(${inner}) AS src`;
  }

  const cell = `h3_h3_to_string(h3_latlng_to_cell(ST_Y(geometry), ST_X(geometry), ${resolution}))`;
  return { sql: `SELECT ${cell} AS h3, ${agg} AS value FROM ${from} GROUP BY 1`, datasets };
}
