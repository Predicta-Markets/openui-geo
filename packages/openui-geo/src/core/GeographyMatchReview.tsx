// GeographyMatchReview: the distinct values of a host's column that did not match a code of the
// target geography, and the decisions that resolve them. Each decision is a PATCH to geo-server,
// which changes the join only: the source data is never edited. Nothing here calls the model (rule 6).
import { useEffect, useState, type CSSProperties } from "react";
import type { CodeItem, MatchAction, MatchRow, MatchView } from "./api-types";
import { GeoError } from "./errors";
import { useGeoClient } from "./provider";

/** Confidence at or above which a suggestion shows green and may be accepted in bulk. */
export const GREEN_AT = 0.8;

const IN_JOIN = new Set(["auto", "accepted", "chosen"]);

/** What the view reports after each decision: the join's state, for the host's agent. */
export interface MatchResolution {
  join: string;
  /** The rows in the join, with the code each one matches. */
  accepted: { value: string; code: string }[];
  /** Values the user left out of the map. */
  left_out: string[];
  /** Rows that still do not match a code: suggested or unmatched. */
  unmatched_rows: number;
}

export interface GeographyMatchReviewProps {
  /** The join dataset ID from match_geography. */
  joinId: string;
  /** Called after each decision with the join's state. */
  onResolved?: (resolution: MatchResolution) => void;
}

/** The join's state as the host's agent needs it. */
export function resolutionOf(view: MatchView): MatchResolution {
  return {
    join: view.join,
    accepted: view.rows
      .filter((r) => IN_JOIN.has(r.status) && r.code !== null)
      .map((r) => ({ value: r.value, code: r.code as string })),
    left_out: view.rows.filter((r) => r.status === "left_out").map((r) => r.value),
    unmatched_rows: view.unmatched_rows,
  };
}

/** A suggestion tied with another at the top is never accepted in bulk. */
function isTied(row: MatchRow): boolean {
  const [a, b] = row.candidates;
  return a !== undefined && b !== undefined && a.score === b.score;
}

/** True when "Accept all above" would accept this row. Mirrors geo-server's rule. */
export function acceptAllEligible(row: MatchRow, threshold: number): boolean {
  return row.status === "suggested" && !isTied(row) && row.confidence !== null && row.confidence >= threshold;
}

function messageOf(e: unknown): string {
  return e instanceof GeoError ? e.message : "The match could not be loaded.";
}

const fmt = (n: number) => new Intl.NumberFormat("en-US").format(n);
const shownValue = (v: string) => (v === "" ? "(blank)" : v);

const card: CSSProperties = {
  background: "#ffffff",
  border: "1px solid #e5e7eb",
  borderRadius: 12,
  overflow: "hidden",
  fontFamily: "Inter, system-ui, sans-serif",
  color: "#111827",
  fontSize: 13,
};
const button: CSSProperties = {
  padding: "6px 12px",
  borderRadius: 6,
  border: "1px solid #d1d5db",
  background: "#ffffff",
  fontSize: 12,
  cursor: "pointer",
};
const primary: CSSProperties = { ...button, border: "none", background: "#3b4fd8", color: "#ffffff", fontWeight: 600 };
const cell: CSSProperties = { padding: "10px 14px", borderBottom: "1px solid #eceef1", textAlign: "left", verticalAlign: "middle" };
const muted: CSSProperties = { color: "#4b5563" };

function Confidence({ value }: { value: number | null }) {
  if (value === null) return <span style={{ ...muted, fontSize: 12 }}>—</span>;
  const high = value >= GREEN_AT;
  const chip: CSSProperties = high
    ? { color: "#166534", background: "#ecfdf3" }
    : { color: "#92400e", background: "#fffbeb" };
  return (
    <span style={{ ...chip, fontSize: 12, fontWeight: 600, padding: "2px 8px", borderRadius: 999 }}>
      {value.toFixed(2)}
    </span>
  );
}

function suggestionText(row: MatchRow): string {
  if (row.status === "left_out") return "Left out of map";
  if (row.status === "unmatched") return "No match in this geography";
  if (row.status === "suggested") return row.candidates[0]?.name ?? row.code ?? "";
  return row.name ?? row.code ?? "";
}

export function GeographyMatchReview({ joinId, onResolved }: GeographyMatchReviewProps) {
  const client = useGeoClient();
  const [view, setView] = useState<MatchView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [picking, setPicking] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [codes, setCodes] = useState<CodeItem[]>([]);

  useEffect(() => {
    let live = true;
    setView(null);
    setError(null);
    client
      .getMatch(joinId)
      .then((v) => live && setView(v))
      .catch((e: unknown) => live && setError(messageOf(e)));
    return () => {
      live = false;
    };
  }, [client, joinId]);

  // The picker searches the target boundary's codes. Typing waits briefly before each search.
  const target = view?.target;
  useEffect(() => {
    if (picking === null || target === undefined) return;
    let live = true;
    const timer = setTimeout(() => {
      client
        .searchCodes(target, query, 20)
        .then((r) => live && setCodes(r.codes))
        .catch((e: unknown) => live && setError(messageOf(e)));
    }, 150);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [client, picking, query, target]);

  const decide = async (action: MatchAction) => {
    setBusy(true);
    setError(null);
    try {
      const next = await client.patchMatch(joinId, action);
      setView(next);
      setPicking(null);
      setQuery("");
      onResolved?.(resolutionOf(next));
    } catch (e) {
      setError(messageOf(e));
    } finally {
      setBusy(false);
    }
  };

  const openPicker = (value: string) => {
    setError(null);
    setCodes([]);
    setQuery("");
    setPicking(picking === value ? null : value);
  };

  if (error !== null && view === null) {
    return (
      <div role="alert" style={{ ...card, padding: 16, color: "#991b1b" }}>
        {error}
      </div>
    );
  }
  if (view === null) {
    return (
      <div role="status" style={{ ...card, padding: 16, ...muted }}>
        Loading the match
      </div>
    );
  }

  const eligible = view.rows.filter((r) => acceptAllEligible(r, view.accept_all_threshold)).length;
  const thresholdText = String(view.accept_all_threshold);

  return (
    <div style={card}>
      <div style={{ padding: "18px 20px", display: "flex", flexDirection: "column", gap: 4, borderBottom: "1px solid #eceef1" }}>
        <span style={{ fontSize: 18, fontWeight: 600 }}>
          {`${fmt(view.unmatched_rows)} of ${fmt(view.total_rows)} rows didn't match a ${view.level}`}
        </span>
        <span style={{ ...muted, lineHeight: 1.5 }}>
          {`Target: ${view.target} (${view.vintage}). Pick a code, accept the suggestion, or leave the row out of the map.`}
        </span>
      </div>
      {error !== null && (
        <div role="alert" style={{ padding: "10px 20px", color: "#991b1b", borderBottom: "1px solid #eceef1" }}>
          {error}
        </div>
      )}
      <table style={{ width: "100%", borderCollapse: "separate", borderSpacing: 0, fontSize: 13 }}>
        <thead>
          <tr style={{ background: "#f9fafb" }}>
            <th scope="col" style={{ ...cell, width: "24%", fontSize: 12, color: "#4b5563" }}>Value in your data</th>
            <th scope="col" style={{ ...cell, width: "30%", fontSize: 12, color: "#4b5563" }}>Suggested match</th>
            <th scope="col" style={{ ...cell, width: "16%", fontSize: 12, color: "#4b5563" }}>Confidence</th>
            <th scope="col" style={{ ...cell, width: "30%", fontSize: 12, color: "#4b5563" }}>Action</th>
          </tr>
        </thead>
        <tbody>
          {view.rows.map((row) => (
            <RowView
              key={row.value}
              row={row}
              busy={busy}
              picking={picking === row.value}
              query={query}
              codes={codes}
              onPick={() => openPicker(row.value)}
              onQuery={setQuery}
              onDecide={decide}
            />
          ))}
        </tbody>
      </table>
      <div
        style={{
          padding: "16px 20px",
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 16,
          borderTop: "1px solid #eceef1",
          background: "#f9fafb",
        }}
      >
        <span style={muted}>Accepting changes the join only; your source data is not edited.</span>
        <div style={{ display: "flex", gap: 10, alignItems: "center" }}>
          <button
            type="button"
            style={{ ...button, padding: "9px 14px", fontSize: 13 }}
            disabled={busy || eligible === 0}
            onClick={() => decide({ action: "accept_all_above", threshold: view.accept_all_threshold })}
          >
            {`Accept all above ${thresholdText}`}
          </button>
          <button
            type="button"
            disabled
            aria-describedby="geo-match-draw-help"
            style={{ padding: "9px 14px", borderRadius: 8, border: "none", background: "#111827", color: "#ffffff", fontSize: 13, fontWeight: 600, opacity: 0.5, cursor: "not-allowed" }}
          >
            Draw map
          </button>
        </div>
      </div>
      <p id="geo-match-draw-help" style={{ ...muted, fontSize: 12, margin: 0, padding: "0 20px 12px", textAlign: "right", background: "#f9fafb" }}>
        Drawing matched areas on a map is not available yet.
      </p>
    </div>
  );
}

function RowView(props: {
  row: MatchRow;
  busy: boolean;
  picking: boolean;
  query: string;
  codes: CodeItem[];
  onPick: () => void;
  onQuery: (q: string) => void;
  onDecide: (a: MatchAction) => void;
}) {
  const { row, busy, picking, query, codes, onPick, onQuery, onDecide } = props;
  const value = row.value;
  const leaveOut = () => onDecide({ action: "leave_out", value });
  return (
    <>
      <tr>
        <th scope="row" style={{ ...cell, fontWeight: 500 }}>{shownValue(value)}</th>
        <td style={cell}>{suggestionText(row)}</td>
        <td style={cell}>
          <Confidence value={row.status === "suggested" || row.status === "auto" || row.status === "accepted" || row.status === "chosen" ? row.confidence : null} />
        </td>
        <td style={cell}>
          <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
            {row.status === "suggested" && (
              <button type="button" style={primary} disabled={busy} onClick={() => onDecide({ action: "accept", value })}>
                Accept
              </button>
            )}
            <button type="button" style={button} disabled={busy} aria-expanded={picking} onClick={onPick}>
              Choose…
            </button>
            {row.status !== "left_out" && (
              <button type="button" style={button} disabled={busy} onClick={leaveOut}>
                Leave out of map
              </button>
            )}
          </div>
        </td>
      </tr>
      {picking && (
        <tr>
          <td colSpan={4} style={{ ...cell, background: "#f9fafb" }}>
            <label style={{ display: "flex", flexDirection: "column", gap: 6, fontSize: 12, color: "#4b5563" }}>
              Search codes
              <input
                type="search"
                value={query}
                onChange={(e) => onQuery(e.target.value)}
                style={{ padding: "6px 8px", border: "1px solid #d1d5db", borderRadius: 6, fontSize: 13, maxWidth: 320 }}
              />
            </label>
            <ul style={{ listStyle: "none", padding: 0, margin: "8px 0 0", display: "flex", flexDirection: "column", gap: 4 }}>
              {codes.map((c) => (
                <li key={c.code}>
                  <button
                    type="button"
                    style={{ ...button, width: "100%", textAlign: "left" }}
                    disabled={busy}
                    onClick={() => onDecide({ action: "choose", value, code: c.code })}
                  >
                    {`${c.name ?? c.code} (${c.code})`}
                  </button>
                </li>
              ))}
              {codes.length === 0 && <li style={muted}>No codes match.</li>}
            </ul>
          </td>
        </tr>
      )}
    </>
  );
}
