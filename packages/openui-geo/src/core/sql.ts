/** Trim, collapse whitespace outside quotes and strip trailing semicolons.
 * Quoted strings ('..') and identifiers (".."), are left untouched; case is kept. */
export function normaliseSql(sql: string): string {
  let out = "";
  let i = 0;
  let pendingSpace = false;
  while (i < sql.length) {
    const ch = sql.charAt(i);
    if (ch === "'" || ch === '"') {
      let j = i + 1;
      while (j < sql.length) {
        if (sql[j] === ch) {
          if (sql[j + 1] === ch) j += 2;
          else break;
        } else j++;
      }
      if (pendingSpace && out) out += " ";
      pendingSpace = false;
      out += sql.slice(i, j + 1);
      i = j + 1;
    } else if (/\s/.test(ch)) {
      pendingSpace = true;
      i++;
    } else {
      if (pendingSpace && out) out += " ";
      pendingSpace = false;
      out += ch;
      i++;
    }
  }
  return out.replace(/(?:\s*;)+\s*$/, "");
}

export function queryKey(sql: string, datasets: readonly string[]): string {
  return JSON.stringify([normaliseSql(sql), [...new Set(datasets)].sort()]);
}

/** Dataset IDs are table names: `ds_` then lowercase letters, digits and underscores. */
export const DATASET_ID = /^ds_[a-z0-9_]+$/;
const IDENT = /^[A-Za-z_][A-Za-z0-9_]*$/;

/** Quote a model-written identifier. Throws unless it is a plain identifier. */
export function quoteIdent(name: string): string {
  if (!IDENT.test(name)) throw new Error(`"${name}" is not a column name`);
  return `"${name.replace(/"/g, '""')}"`;
}

export interface DatasetRowsInput {
  dataset: string;
  /** Declared column names. Only these are selected, so geometry never reaches the table. */
  columns: readonly string[];
  /** Must be one of `columns`. Omitted means no ORDER BY. */
  sortBy?: string;
  /** Feature id column. Selected only when set. */
  idField?: string;
  limit: number;
}

/**
 * SELECT for a dataset table: declared columns only (a range column's high end is one of them),
 * sorted descending, with LIMIT.
 * Throws before any request is made when an identifier fails the checks.
 */
export function datasetRowsSql(input: DatasetRowsInput): string {
  const { dataset, columns, sortBy, idField, limit } = input;
  if (!DATASET_ID.test(dataset)) throw new Error(`"${dataset}" is not a dataset ID`);
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) throw new Error("limit must be 1 to 100");
  for (const c of columns) quoteIdent(c);
  if (sortBy !== undefined && !columns.includes(sortBy)) throw new Error(`sortBy "${sortBy}" is not a declared column`);
  const selected = [...new Set([...columns, ...(idField ? [idField] : [])])];
  if (idField !== undefined) quoteIdent(idField);
  const select = selected.map(quoteIdent).join(", ");
  const order = sortBy !== undefined ? ` ORDER BY ${quoteIdent(sortBy)} DESC` : "";
  return `SELECT ${select} FROM ${dataset}${order} LIMIT ${limit}`;
}
