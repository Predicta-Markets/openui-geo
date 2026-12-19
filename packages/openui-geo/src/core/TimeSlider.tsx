// TimeSlider: steps through a dataset's periods and sets the selected period on the GeoMap. Layers
// bound to the dataset filter themselves locally (see VectorLayer), so stepping makes no request
// beyond the one brief read per dataset, and nothing goes to the model (rule 6). Observed periods
// are a solid track; projected periods are dashed, and the selected label says "Projected".
import { useEffect, useMemo, useState, type CSSProperties, type KeyboardEvent } from "react";
import { usePeriods } from "./hooks";
import { useGeoMapContext } from "./layer-registry";
import { indexOfPeriod, stepPeriods, type PeriodKind, type PeriodStep } from "./periods";

export interface TimeSliderProps {
  /** Dataset ID whose periods are stepped through (a projection, or any dataset with a period column). */
  dataset: string;
  /** The column the tiles carry the period in. Default "period". */
  periodField?: string;
  /** Start playing on load, stepping to the last period and stopping there. Off under reduced motion. */
  autoplay?: boolean;
  /**
   * How far one step goes. For a date-form dataset, `month` steps every month and `year` steps
   * one period per year. A year-form dataset always steps one period at a time, so `month` means
   * the same as `year` there.
   */
  step?: PeriodStep;
  /** The period to start on: a year ("2024") or an ISO date. Default: the last period (the first when autoplaying). */
  initial?: string | number;
}

/** Time between autoplay steps, in milliseconds. */
export const PLAY_INTERVAL_MS = 800;
const REDUCED_MOTION = "(prefers-reduced-motion: reduce)";
const ACCENT = "#3b4fd8";
const INK = "#111827";
const MUTED = "#4b5563";

function prefersReducedMotion(): boolean {
  return typeof window !== "undefined" && typeof window.matchMedia === "function"
    ? window.matchMedia(REDUCED_MOTION).matches
    : false;
}

/** A period as people read it: "2024" for a year, "Mar 2028" for an ISO date. */
export function periodLabel(value: string, kind: PeriodKind): string {
  if (kind === "year") return value;
  return new Intl.DateTimeFormat("en", { month: "short", year: "numeric", timeZone: "UTC" }).format(
    new Date(`${value}T00:00:00Z`),
  );
}

const panel: CSSProperties = {
  boxSizing: "border-box",
  display: "flex",
  flexDirection: "column",
  gap: 6,
  width: 360,
  maxWidth: "calc(100% - 24px)",
  padding: "10px 12px",
  background: "#ffffff",
  border: "1px solid #e5e7eb",
  borderRadius: 10,
  fontSize: 12,
  color: INK,
};
const playButton: CSSProperties = {
  width: 32,
  height: 32,
  flex: "none",
  padding: 0,
  borderRadius: 999,
  border: "1px solid #d1d5db",
  background: "#ffffff",
  cursor: "pointer",
  display: "flex",
  alignItems: "center",
  justifyContent: "center",
};
const label: CSSProperties = { position: "absolute", top: 0, whiteSpace: "nowrap", fontSize: 11, color: MUTED };

/** The horizontal inset of the track, so the native thumb stays inside the labels' range. */
const INSET = 7;
/** A CSS left offset for position `i` of `last` along the track. */
const at = (i: number, last: number) =>
  `calc(${INSET}px + (100% - ${2 * INSET}px) * ${last <= 0 ? 0 : i / last})`;
/** How a label sits on its position: the first and last labels hang inward, so they stay in the box. */
const anchor = (i: number, last: number) => (i === 0 ? "none" : i === last ? "translateX(-100%)" : "translateX(-50%)");

export function TimeSlider({ dataset, periodField = "period", autoplay = false, step = "year", initial }: TimeSliderProps) {
  const { registry } = useGeoMapContext();
  const periods = usePeriods(dataset);
  const steps = useMemo(() => (periods.data ? stepPeriods(periods.data, step) : []), [periods.data, step]);
  const kind: PeriodKind = periods.data?.kind ?? "year";
  const last = steps.length - 1;

  const [reduced, setReduced] = useState(prefersReducedMotion);
  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const query = window.matchMedia(REDUCED_MOTION);
    const onChange = () => setReduced(query.matches);
    query.addEventListener?.("change", onChange);
    return () => query.removeEventListener?.("change", onChange);
  }, []);

  // The position the user or autoplay set. Until then the start position applies; it follows the data.
  const [pos, setPos] = useState<number | undefined>(undefined);
  const [playing, setPlaying] = useState(autoplay && !reduced);
  useEffect(() => setPos(undefined), [dataset, step]);

  const startAt = (() => {
    if (steps.length === 0) return 0;
    const named = indexOfPeriod(steps, initial);
    if (named >= 0) return named;
    return autoplay && !reduced ? 0 : Math.max(last, 0);
  })();
  const current = Math.min(Math.max(pos ?? startAt, 0), Math.max(last, 0));
  const selected = steps[current];

  // The selected period goes to the registry. Clearing it on unmount (or a new dataset) returns the
  // bound layers to unfiltered. Neither effect fetches anything.
  const value = selected?.value;
  useEffect(() => {
    if (value !== undefined) registry.setPeriod(dataset, { field: periodField, value });
  }, [registry, dataset, periodField, value]);
  useEffect(() => () => registry.setPeriod(dataset, undefined), [registry, dataset]);

  // Autoplay: one step every PLAY_INTERVAL_MS, stopping at the last period.
  useEffect(() => {
    if (reduced) setPlaying(false);
  }, [reduced]);
  useEffect(() => {
    if (!playing || steps.length === 0) return;
    if (current >= last) {
      setPlaying(false);
      return;
    }
    const timer = window.setTimeout(() => setPos(current + 1), PLAY_INTERVAL_MS);
    return () => window.clearTimeout(timer);
  }, [playing, current, last, steps.length]);

  if (periods.status === "error") {
    return (
      <div role="alert" style={panel}>
        Can't step through this dataset. {periods.error?.message}
      </div>
    );
  }
  if (!periods.data) {
    return <div style={panel}>Loading periods</div>;
  }

  const go = (n: number) => {
    setPlaying(false);
    setPos(Math.min(Math.max(n, 0), last));
  };
  const togglePlay = () => {
    if (playing) {
      setPlaying(false);
      return;
    }
    if (current >= last) setPos(0);
    setPlaying(true);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    let next: number;
    switch (e.key) {
      case "ArrowLeft":
      case "ArrowDown":
        next = current - 1;
        break;
      case "ArrowRight":
      case "ArrowUp":
        next = current + 1;
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = last;
        break;
      default:
        return;
    }
    e.preventDefault();
    go(next);
  };

  // Observed periods are the leading run up to the last observed one; the rest are projected.
  const lastObserved = steps.reduce((found, p, i) => (p.projected ? found : i), -1);
  const pct = (i: number) => (last <= 0 ? 0 : (i / last) * 100);
  const selectedLabel = selected ? periodLabel(selected.value, kind) : "";
  const unit = kind === "date" && step === "month" ? "months" : "years";
  const selectedProjected = selected?.projected ?? false;

  return (
    <div role="group" aria-label="Period" style={panel}>
      <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
        <button
          type="button"
          aria-label={playing ? "Pause" : `Play through ${unit}`}
          onClick={togglePlay}
          style={playButton}
        >
          <svg width="10" height="12" aria-hidden="true" focusable="false">
            {playing ? (
              <>
                <rect x="1" y="1" width="3" height="10" fill={INK} />
                <rect x="6" y="1" width="3" height="10" fill={INK} />
              </>
            ) : (
              <path d="M1 1 L9 6 L1 11 Z" fill={INK} />
            )}
          </svg>
        </button>
        <div style={{ flex: 1, minWidth: 0 }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8, color: MUTED }}>
            <span>
              {playing ? "Playing" : "Paused"} at <strong style={{ color: INK }}>{selectedLabel}</strong>
            </span>
            {selectedProjected && (
              <span
                style={{
                  padding: "1px 8px",
                  border: `1px dashed ${ACCENT}`,
                  borderRadius: 999,
                  color: ACCENT,
                  fontSize: 11,
                  fontWeight: 600,
                }}
              >
                Projected
              </span>
            )}
          </div>
          <div style={{ position: "relative", height: 14, marginTop: 6 }}>
            <svg
              aria-hidden="true"
              focusable="false"
              style={{ position: "absolute", left: INSET, top: 0, width: `calc(100% - ${2 * INSET}px)`, height: 14, overflow: "visible" }}
            >
              {lastObserved >= 0 && (
                <line x1="0%" x2={`${pct(lastObserved)}%`} y1="7" y2="7" stroke={INK} strokeWidth={3} strokeLinecap="round" />
              )}
              {lastObserved < last && (
                <line
                  x1={`${lastObserved < 0 ? 0 : pct(lastObserved)}%`}
                  x2="100%"
                  y1="7"
                  y2="7"
                  stroke={ACCENT}
                  strokeWidth={3}
                  strokeDasharray="6 5"
                />
              )}
              {lastObserved >= 0 && <circle cx={`${pct(lastObserved)}%`} cy="7" r="4" fill={INK} />}
            </svg>
            <input
              type="range"
              min={0}
              max={Math.max(last, 0)}
              step={1}
              value={current}
              aria-label="Period"
              aria-valuetext={selected ? `${selectedLabel}, ${selectedProjected ? "projected" : "observed"}` : undefined}
              onChange={(e) => go(Number(e.target.value))}
              onKeyDown={onKeyDown}
              style={{ position: "absolute", left: 0, top: 0, width: "100%", height: 14, margin: 0, background: "transparent", accentColor: ACCENT }}
            />
          </div>
          <div style={{ position: "relative", height: 16, marginTop: 4 }}>
            {current !== 0 && (
              <span style={{ ...label, left: at(0, last) }}>{periodLabel(steps[0]!.value, kind)}</span>
            )}
            {current !== last && last > 0 && (
              <span style={{ ...label, left: at(last, last), transform: anchor(last, last) }}>
                {periodLabel(steps[last]!.value, kind)}
              </span>
            )}
            {selected && (
              <span style={{ ...label, left: at(current, last), transform: anchor(current, last), color: INK, fontWeight: 600 }}>
                {selectedLabel}
              </span>
            )}
          </div>
        </div>
      </div>
      <div style={{ fontSize: 11, color: MUTED, lineHeight: 1.4 }}>
        Solid line: observed history. Dashed: projected periods.
      </div>
    </div>
  );
}
