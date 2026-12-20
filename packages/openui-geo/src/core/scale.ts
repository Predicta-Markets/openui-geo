// Scale maths for VectorLayer and MapLegend: class boundaries, colours, labels and MapLibre colour
// expressions. Pure functions, no OpenUI imports (rule 4).
//
// Class model: `breaks` are every boundary, both outer ends included. N+1 breaks make N classes,
// class i holds [breaks[i], breaks[i+1]), and the last class is closed. Values outside the first and
// last break take the first and last class colour, so out-of-range data is never blank.
import { categoricalColors, divergingColors, NO_DATA, sequentialColors } from "./palette";

export type ScaleKind = "sequential" | "diverging" | "categorical";
export type CategoryValue = string | number;

/** Equal-width classes over model-given bounds: `count` classes between `min` and `max`. */
export interface ClassesSpec {
  count: number;
  min: number;
  max: number;
}

/** Caps. The schema enforces the same numbers; the core repeats them so it never draws an unlisted colour. */
export const LIMITS = {
  sequentialClasses: { min: 2, max: 5 },
  divergingNegative: { min: 1, max: 2 },
  divergingPositive: { min: 1, max: 4 },
  divergingClassCounts: [2, 4] as const,
  categories: { min: 1, max: 4 },
} as const;

export interface NumericScale {
  kind: "sequential" | "diverging";
  /** Every class boundary, outer ends included, ascending. `colors.length === breaks.length - 1`. */
  breaks: number[];
  /** One colour per class, from low to high. */
  colors: string[];
  noData: string;
}

export interface CategoricalScale {
  kind: "categorical";
  categories: CategoryValue[];
  /** One colour per category, in the same order. */
  colors: string[];
  noData: string;
}

export type Scale = NumericScale | CategoricalScale;

const MINUS = "−";

/** Boundaries of `count` equal-width classes over [min, max], both ends included. */
export function equalIntervalBreaks(spec: ClassesSpec, kind: "sequential" | "diverging"): number[] {
  if (!(spec.min < spec.max)) throw new RangeError("classes need min below max");
  if (kind === "diverging") {
    if (spec.min !== -spec.max) throw new RangeError("a diverging scale needs min = -max, so that 0 is a boundary");
    if (!(LIMITS.divergingClassCounts as readonly number[]).includes(spec.count)) {
      throw new RangeError("a diverging scale takes 2 or 4 classes");
    }
  } else if (!Number.isInteger(spec.count) || spec.count < LIMITS.sequentialClasses.min || spec.count > LIMITS.sequentialClasses.max) {
    throw new RangeError("a sequential scale takes 2 to 5 classes");
  }
  const breaks: number[] = [];
  for (let k = 0; k <= spec.count; k++) {
    if (k === 0) breaks.push(spec.min);
    else if (k === spec.count) breaks.push(spec.max);
    else if (kind === "diverging" && k * 2 === spec.count) breaks.push(0);
    else breaks.push(spec.min + (k * (spec.max - spec.min)) / spec.count);
  }
  return breaks;
}

/** A sequential or diverging scale from explicit breaks (both ends included), or from classes. */
export function numericScale(
  kind: "sequential" | "diverging",
  input: { breaks?: readonly number[]; classes?: ClassesSpec },
): NumericScale {
  if ((input.breaks === undefined) === (input.classes === undefined)) {
    throw new RangeError("give exactly one of breaks or classes");
  }
  const breaks = input.breaks ? [...input.breaks] : equalIntervalBreaks(input.classes!, kind);
  for (let i = 1; i < breaks.length; i++) {
    if (!(breaks[i]! > breaks[i - 1]!)) throw new RangeError("breaks must be strictly ascending");
  }
  const count = breaks.length - 1;
  if (kind === "sequential") {
    if (count < LIMITS.sequentialClasses.min || count > LIMITS.sequentialClasses.max) {
      throw new RangeError("a sequential scale takes 2 to 5 classes (3 to 6 breaks)");
    }
    return { kind, breaks, colors: sequentialColors(count), noData: NO_DATA };
  }
  const zero = breaks.indexOf(0);
  if (zero < 0) throw new RangeError("a diverging scale needs 0 among its breaks");
  const negative = zero; // classes that end at or below 0
  const positive = count - zero;
  const neg = LIMITS.divergingNegative;
  const pos = LIMITS.divergingPositive;
  if (negative < neg.min || negative > neg.max || positive < pos.min || positive > pos.max) {
    throw new RangeError("a diverging scale takes 1 or 2 classes below 0 and 1 to 4 above it");
  }
  return { kind, breaks, colors: divergingColors(negative, positive), noData: NO_DATA };
}

/** A categorical scale: 1 to 4 unique categories of one type (all text or all numbers). */
export function categoricalScale(categories: readonly CategoryValue[]): CategoricalScale {
  if (categories.length < LIMITS.categories.min || categories.length > LIMITS.categories.max) {
    throw new RangeError(`a categorical scale holds ${LIMITS.categories.min} to ${LIMITS.categories.max} categories`);
  }
  if (new Set(categories).size !== categories.length) throw new RangeError("categories must be unique");
  if (new Set(categories.map((c) => typeof c)).size > 1) throw new RangeError("categories must all be text or all numbers");
  return { kind: "categorical", categories: [...categories], colors: categoricalColors(categories.length), noData: NO_DATA };
}

/**
 * Signed label for a value. Diverging labels get a real minus and a plus, and 0 stays bare:
 * `−5`, `0`, `+15`. `units` (such as `%`) follows the number; a word unit joins after a space.
 */
export function formatValue(value: number, scale: { kind: ScaleKind }, units?: string): string {
  if (!Number.isFinite(value)) throw new RangeError("only finite numbers have a label");
  const magnitude = new Intl.NumberFormat("en-GB", { maximumFractionDigits: 2 }).format(Math.abs(value));
  let text: string;
  if (value < 0) text = `${MINUS}${magnitude}`;
  else if (value > 0 && scale.kind === "diverging") text = `+${magnitude}`;
  else text = magnitude;
  if (!units) return text;
  return /^[a-z]/i.test(units) ? `${text} ${units}` : `${text}${units}`;
}

/**
 * The legend's tick labels, one per boundary. `units` goes on the first and last label only,
 * as the mockup shows (`−5%`, `0`, `+10`, `+20`, `+30%`).
 */
export function breakLabels(scale: NumericScale, units?: string): string[] {
  const last = scale.breaks.length - 1;
  return scale.breaks.map((b, i) => formatValue(b, scale, i === 0 || i === last ? units : undefined));
}

/**
 * The colour of a value, with the same classes as the map fill. A value on a boundary takes the
 * class above it; values outside the outer boundaries take the outer class (clamped).
 */
export function colorFor(scale: Scale, value: unknown): string {
  if (scale.kind === "categorical") {
    const i = scale.categories.findIndex((c) => c === value);
    return i < 0 ? scale.noData : scale.colors[i]!;
  }
  if (typeof value !== "number" || !Number.isFinite(value)) return scale.noData;
  const inner = scale.breaks.slice(1, -1);
  return scale.colors[inner.filter((b) => b <= value).length]!;
}

/**
 * MapLibre paint expression for the fill colour. Built only from the column name, numbers,
 * category values and palette hex values. Missing or non-numeric values take the no-data colour.
 */
export function colorExpression(column: string, scale: Scale): unknown[] {
  if (scale.kind === "categorical") {
    const pairs = scale.categories.flatMap((c, i) => [c, scale.colors[i]!]);
    return ["match", ["get", column], ...pairs, scale.noData];
  }
  // step: below the first inner boundary is class 0 (so values under the outer end clamp to it),
  // and at or above the last inner boundary is the top class (values over the outer end clamp to it).
  const steps: unknown[] = ["step", ["get", column], scale.colors[0]!];
  scale.breaks.slice(1, -1).forEach((b, i) => steps.push(b, scale.colors[i + 1]!));
  return ["case", ["==", ["typeof", ["get", column]], "number"], steps, scale.noData];
}

/** What a change is measured in: the difference, or the difference as a share of the baseline. */
export type ChangeMeasure = "absolute" | "percent";

/** The extent of the change values, from the lowest to the highest. */
export interface ChangeExtent {
  min: number;
  max: number;
}

/** The width of a class on an empty side: a third of the other extreme, or 1 when that is 0. */
function emptySideWidth(other: number): number {
  return Math.abs(other) / 3 || 1;
}

/**
 * Class boundaries for a change scale, centred on 0. 0 is always a boundary. Below 0: two classes
 * split evenly from the data minimum to 0 when data goes below 0, else one class. Above 0: three
 * classes split evenly from 0 to the data maximum when data goes above 0, else one class. An empty
 * side keeps one class of a third of the other extreme, so the scale stays valid. There is no
 * neutral band: the class nearest 0 takes the palette's lightest colour (see palette.ts).
 */
export function changeBreaks(extent: ChangeExtent): number[] {
  const { min, max } = extent;
  if (!Number.isFinite(min) || !Number.isFinite(max) || min > max) {
    throw new RangeError("a change extent needs finite values with min at most max");
  }
  const breaks: number[] = [];
  if (min < 0) breaks.push(min, min / 2, 0);
  else breaks.push(-emptySideWidth(max), 0);
  if (max > 0) breaks.push(max / 3, (2 * max) / 3, max);
  else breaks.push(emptySideWidth(min));
  return breaks;
}

/** The diverging scale for a change extent, with its units (`%` for a percentage change). */
export function changeScale(extent: ChangeExtent, measure: ChangeMeasure): { scale: NumericScale; units?: string } {
  return {
    scale: numericScale("diverging", { breaks: changeBreaks(extent) }),
    units: measure === "percent" ? "%" : undefined,
  };
}

/** A signed change label: a real minus, an explicit plus, and `%` for a percentage: `+41%`, `−3.2`. */
export function formatSigned(value: number, measure: ChangeMeasure): string {
  return formatValue(value, { kind: "diverging" }, measure === "percent" ? "%" : undefined);
}
