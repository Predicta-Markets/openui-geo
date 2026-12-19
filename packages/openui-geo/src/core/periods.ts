// The one module that knows the dataset brief's period shape. OUG-16 owns the brief; until it
// lands, this adapter reads the tolerant shapes below and nothing else in core depends on them.
// Only this file changes when the brief's field names are final.
//
// Accepted brief shapes (the list lives under `periods`, or `period_values` when that is set):
//   - [{ "period": "2019", "is_projected": false }, ...]
//   - ["2019", "2020", ...] with `projected_from: "2025"` (periods from that value on are projected)
import type { BriefDetail } from "./api-types";
import { GeoError } from "./errors";

/**
 * The brief tier that carries the period list. The short brief is one line of text
 * (`{id, brief}`), so the structured periods can only live in the full brief.
 */
export const PERIODS_BRIEF_DETAIL: BriefDetail = "full";

export type PeriodKind = "year" | "date";
/** How a TimeSlider steps. For a year-form dataset, `month` steps one period, the same as `year`. */
export type PeriodStep = "year" | "month";

export interface PeriodOption {
  /** Canonical string: "2019" for a year, "2019-01-01" for an ISO date. */
  value: string;
  projected: boolean;
}

export interface PeriodSet {
  kind: PeriodKind;
  /** Ascending by value. */
  periods: PeriodOption[];
  /** The last period that is not projected, or undefined when every period is projected. */
  lastObserved: string | undefined;
}

const YEAR = /^\d{4}$/;
const DATE = /^(\d{4})-(\d{2})-(\d{2})$/;

function invalid(message: string): GeoError {
  return new GeoError("invalid_response", message);
}

/** The canonical string for one raw period value, and its form. Throws on any other shape. */
function canonical(raw: unknown): { value: string; kind: PeriodKind } {
  if (typeof raw === "number" && Number.isInteger(raw) && raw >= 1000 && raw <= 9999) {
    return { value: String(raw), kind: "year" };
  }
  if (typeof raw === "string") {
    if (YEAR.test(raw)) return { value: raw, kind: "year" };
    if (DATE.test(raw)) return { value: raw, kind: "date" };
  }
  throw invalid(`A period must be a four-digit year or an ISO date (YYYY-MM-DD), got ${JSON.stringify(raw)}.`);
}

/**
 * Reads the periods of a dataset from its brief. Throws a GeoError (`invalid_response`) when the
 * brief has no periods in a known shape, or when years and dates are mixed (one form per file).
 */
export function parsePeriods(brief: unknown): PeriodSet {
  const b = (brief ?? {}) as Record<string, unknown>;
  const list = Array.isArray(b.periods) ? b.periods : Array.isArray(b.period_values) ? b.period_values : undefined;
  if (!list) throw invalid("The dataset brief has no list of periods.");
  if (list.length === 0) throw invalid("The dataset brief lists no periods.");

  const projectedFrom = typeof b.projected_from === "string" ? b.projected_from : undefined;
  const rows: { value: string; kind: PeriodKind; projected: boolean }[] = list.map((item) => {
    if (item && typeof item === "object" && "period" in item) {
      const row = item as { period: unknown; is_projected?: unknown };
      if (row.is_projected !== undefined && typeof row.is_projected !== "boolean") {
        throw invalid("A period's is_projected must be true or false.");
      }
      return { ...canonical(row.period), projected: row.is_projected === true };
    }
    const c = canonical(item);
    return { ...c, projected: projectedFrom !== undefined && c.value >= canonical(projectedFrom).value };
  });

  const kinds = new Set(rows.map((r) => r.kind));
  if (kinds.size > 1) throw invalid("A dataset's periods must all be years or all be ISO dates, not both.");

  const sorted = [...rows].sort((a, b) => (a.value < b.value ? -1 : a.value > b.value ? 1 : 0));
  const periods = sorted.filter((r, i) => i === 0 || r.value !== sorted[i - 1]!.value);
  const observed = periods.filter((r) => !r.projected);
  return {
    kind: rows[0]!.kind,
    periods: periods.map(({ value, projected }) => ({ value, projected })),
    lastObserved: observed.at(-1)?.value,
  };
}

/**
 * The periods a TimeSlider steps through. A year-form set always steps one period at a time.
 * A date-form set steps by month (every period) or by year (the periods in the first period's
 * month, so one per year).
 */
export function stepPeriods(set: PeriodSet, step: PeriodStep = "year"): PeriodOption[] {
  if (set.kind === "year" || step === "month") return set.periods;
  const month = set.periods[0]!.value.slice(5, 7);
  return set.periods.filter((p) => p.value.slice(5, 7) === month);
}

/** Finds the index of a period by its value (year number, year string or ISO date), or -1. */
export function indexOfPeriod(periods: readonly PeriodOption[], value: string | number | undefined): number {
  if (value === undefined) return -1;
  const wanted = typeof value === "number" ? String(value) : value;
  return periods.findIndex((p) => p.value === wanted);
}
