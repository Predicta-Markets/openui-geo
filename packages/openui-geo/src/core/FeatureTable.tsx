import { useState, type CSSProperties, type ReactNode } from "react";
import type { Row } from "./api-types";
import { readableError, GeoError } from "./errors";
import { useFeatureInteraction } from "./interaction";
import { useRows } from "./hooks";

export type FeatureFormat = "text" | "number" | "percent" | "signed percent" | "range";

export interface FeatureTableColumn {
  /** Column in the rows. Identifier only. */
  name: string;
  label?: string;
  /** Defaults to text. `percent` and `signed percent` read a fraction: 0.41 shows as 41%. */
  format?: FeatureFormat;
  /** For `range`: the column that holds the high end. Shown as part of this column, not on its own. */
  highField?: string;
  /** Dashed header and a "Projected" tag. */
  projected?: boolean;
}

export interface FeatureTableProps {
  /** Dataset to read (sorted, limited and selected by geo-server through `datasetRowsSql`). */
  dataset?: string;
  /** SQL as written. Used instead of `dataset`. The query does its own ORDER BY and LIMIT. */
  query?: string;
  /** Dataset whose features the rows link to. Defaults to `dataset` when there is no `query`. */
  linkDataset?: string;
  columns: FeatureTableColumn[];
  /** Descending. Dataset tables sort in SQL; query tables sort the returned rows on the client. */
  sortBy?: string;
  /** Rows shown and sent to the server. Default 10. */
  limit?: number;
  /** Feature id column. Query tables default to `feature_id`, then `id`. */
  idField?: string;
}

const INK = "#111827";
const MUTED = "#4b5563";
const POSITIVE = "#9a3412";
const NEGATIVE = "#1e40af";

const table: CSSProperties = { width: "100%", borderCollapse: "separate", borderSpacing: 0, fontSize: 14, color: INK };
const cell: CSSProperties = { padding: "11px 18px", borderBottom: "1px solid #eceef1", textAlign: "left" };
const head: CSSProperties = { ...cell, fontSize: 12, fontWeight: 600, color: MUTED, background: "#f9fafb" };
const note: CSSProperties = { margin: 0, padding: "10px 18px", fontSize: 12, color: MUTED };
const frame: CSSProperties = {
  fontFamily: "Inter, system-ui, sans-serif",
  background: "#fff",
  border: "1px solid #e5e7eb",
  borderRadius: 12,
  overflow: "hidden",
};

const number = new Intl.NumberFormat("en-GB", { maximumFractionDigits: 0 });

function formatNumber(v: unknown): string {
  if (typeof v === "number" && Number.isFinite(v)) return number.format(v);
  return v === null || v === undefined ? "" : String(v);
}

function formatCell(v: unknown, format: FeatureFormat | undefined): string {
  if (typeof v !== "number" || !Number.isFinite(v)) return v === null || v === undefined ? "" : String(v);
  switch (format) {
    case "percent":
      return `${number.format(v * 100)}%`;
    case "signed percent": {
      const pct = number.format(Math.abs(v * 100));
      if (v > 0) return `+${pct}%`;
      if (v < 0) return `−${pct}%`;
      return `${pct}%`;
    }
    default:
      return formatNumber(v);
  }
}

function cellContent(row: Row, c: FeatureTableColumn): string {
  if (c.format === "range") {
    const low = formatNumber(row[c.name]);
    const high = formatNumber(c.highField ? row[c.highField] : undefined);
    return `${low} – ${high}`;
  }
  return formatCell(row[c.name], c.format);
}

const isNumeric = (f: FeatureFormat | undefined) => f !== undefined && f !== "text";

/** Sort key: a number when the value is one, else -Infinity so it falls to the bottom. */
const sortValue = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : -Infinity);

function idKeyFor(props: FeatureTableProps, rows: Row[]): string | undefined {
  if (props.idField) return props.idField;
  if (props.query === undefined) return undefined;
  const first = rows[0];
  if (first && "feature_id" in first) return "feature_id";
  if (first && "id" in first) return "id";
  return undefined;
}

function unlinkedReason(props: FeatureTableProps, linkDataset: string | undefined): string | undefined {
  if (!linkDataset) return "These rows are not linked to a map layer.";
  if (props.query === undefined) {
    return "These rows are not linked. Set idField to the feature id column to link them.";
  }
  return "These rows are not linked. The query needs a feature_id or id column.";
}

/**
 * A plain accessible table of rows for a map answer. Hovering a row highlights its feature on
 * any layer of the same dataset in the same answer (wrap the answer in `GeoAnswer`), and the
 * reverse.
 */
export function FeatureTable(props: FeatureTableProps) {
  const limit = props.limit ?? 10;
  const linkDataset = props.linkDataset ?? (props.query === undefined ? props.dataset : undefined);
  const highFields = new Set(props.columns.map((c) => c.highField).filter((f): f is string => !!f));
  const shown = props.columns.filter((c) => !highFields.has(c.name));

  const source =
    props.query !== undefined
      ? { query: props.query, datasets: [], limit }
      : props.dataset !== undefined
        ? {
            dataset: props.dataset,
            columns: [...new Set(props.columns.flatMap((c) => (c.highField ? [c.name, c.highField] : [c.name])))],
            sortBy: props.sortBy,
            idField: props.idField,
            limit,
          }
        : null;
  const state = useRows(source);
  const { hoveredId, setHovered } = useFeatureInteraction(linkDataset ?? "");

  let rows = state.data ?? [];
  if (props.query !== undefined && props.sortBy) {
    const by = props.sortBy;
    rows = [...rows].sort((a, b) => sortValue(b[by]) - sortValue(a[by]));
  }
  rows = rows.slice(0, limit);

  const idKey = state.status === "success" ? idKeyFor(props, state.data ?? []) : undefined;
  const linked = !!linkDataset && !!idKey;

  let body: ReactNode;
  if (!source) {
    body = <Problem title="This table has no rows to show">Give it a dataset or a query.</Problem>;
  } else if (state.status === "error") {
    const err = state.error as GeoError;
    body = (
      <Problem title="This table couldn't be loaded" code={err.code}>
        {readableError(err)}
      </Problem>
    );
  } else if (state.status !== "success") {
    body = (
      <div role="status" style={{ padding: "18px", fontSize: 13, color: MUTED }}>
        Loading rows
      </div>
    );
  } else {
    body = (
      <>
        <table style={table}>
          <thead>
            <tr>
              {shown.map((c) => (
                <th
                  key={c.name}
                  scope="col"
                  style={{
                    ...head,
                    textAlign: isNumeric(c.format) ? "right" : "left",
                    ...(c.projected ? { borderBottom: "1.5px dashed #374151" } : {}),
                  }}
                >
                  {c.label ?? c.name}
                  {c.projected && (
                    <span
                      style={{
                        marginLeft: 8,
                        fontWeight: 600,
                        color: "#374151",
                        border: "1.5px dashed #374151",
                        borderRadius: 999,
                        padding: "1px 8px",
                      }}
                    >
                      Projected
                    </span>
                  )}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, i) => {
              const id = linked && row[idKey!] !== undefined && row[idKey!] !== null ? String(row[idKey!]) : null;
              const highlighted = id !== null && id === hoveredId;
              return (
                <tr
                  key={id ?? `row-${i}`}
                  data-feature-id={id ?? undefined}
                  tabIndex={id !== null ? 0 : undefined}
                  onMouseEnter={id !== null ? () => setHovered(id) : undefined}
                  onMouseLeave={id !== null ? () => setHovered(null) : undefined}
                  onFocus={id !== null ? () => setHovered(id) : undefined}
                  onBlur={id !== null ? () => setHovered(null) : undefined}
                  style={{ background: highlighted ? "#eef2ff" : undefined }}
                >
                  {shown.map((c, j) =>
                    j === 0 && !isNumeric(c.format) ? (
                      <th key={c.name} scope="row" style={{ ...cell, fontWeight: 500 }}>
                        {cellContent(row, c)}
                      </th>
                    ) : (
                      <td
                        key={c.name}
                        style={{
                          ...cell,
                          textAlign: isNumeric(c.format) ? "right" : "left",
                          color: c.format === "range" ? MUTED : undefined,
                          ...signedStyle(c, row),
                        }}
                      >
                        {cellContent(row, c)}
                      </td>
                    ),
                  )}
                </tr>
              );
            })}
          </tbody>
        </table>
        {!linked && rows.length > 0 && <p style={note}>{unlinkedReason(props, linkDataset)}</p>}
      </>
    );
  }

  return <div style={frame}>{body}</div>;
}

function signedStyle(c: FeatureTableColumn, row: Row): CSSProperties {
  if (c.format !== "signed percent") return {};
  const v = row[c.name];
  if (typeof v !== "number") return {};
  return { fontWeight: 600, color: v > 0 ? POSITIVE : v < 0 ? NEGATIVE : INK };
}

function Problem({ title, code, children }: { title: string; code?: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div role="alert" style={{ padding: 16, color: "#7f1d1d", background: "#fef2f2" }}>
      <strong style={{ fontSize: 14, fontWeight: 600 }}>{title}</strong>
      <p style={{ margin: "6px 0 0", fontSize: 13 }}>{children}</p>
      {code && (
        <>
          <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} style={{ marginTop: 8 }}>
            Show details
          </button>
          {open && <code style={{ display: "block", marginTop: 6, fontSize: 12 }}>{code}</code>}
        </>
      )}
    </div>
  );
}
