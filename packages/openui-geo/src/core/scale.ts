// Scale maths for VectorLayer and MapLegend: class breaks, colours, labels and MapLibre colour
// expressions. Pure functions, no OpenUI imports (rule 4).
import { CATEGORICAL, divergingColors, NO_DATA, rampAt, SEQUENTIAL } from "./palette";

export type ScaleKind = "sequential" | "diverging" | "categorical";

/** Equal-interval classes over model-given bounds. */
export interface ClassesSpec {
  count: number;
  min: number;
  max: number;
}

export interface NumericScale {
  kind: "sequential" | "diverging";
  /** Inner class boundaries, strictly ascending. Class `i` holds values below `breaks[i]`. */
  breaks: number[];
  /** One colour per class: `breaks.length + 1`. */
  colors: string[];
  noData: string;
}

export interface CategoricalScale {
  kind: "categorical";
  categories: string[];
  colors: string[];
  noData: string;
}

export type Scale = NumericScale | CategoricalScale;

const MINUS = "−";

/** Boundaries of `count` equal-width classes over [min, max]; the endpoints are not included. */
export function equalIntervalBreaks(spec: ClassesSpec, kind: "sequential" | "diverging"): number[] {
  if (!(spec.min < spec.max)) throw new RangeError("classes need min < max");
  if (!Number.isInteger(spec.count) || spec.count < 2) throw new RangeError("classes need a whole count of at least 2");
  if (kind === "diverging" && (spec.min !== -spec.max || spec.count % 2 !== 0)) {
    throw new RangeError("a diverging scale needs min = -max and an even count, so that 0 is a class boundary");
  }
  const breaks: number[] = [];
  for (let k = 1; k < spec.count; k++) {
    // Diverging: the middle boundary is exactly zero, whatever the float rounding.
    if (kind === "diverging" && k * 2 === spec.count) breaks.push(0);
    else breaks.push(spec.min + (k * (spec.max - spec.min)) / spec.count);
  }
  return breaks;
}

function assertAscending(breaks: readonly number[]): void {
  for (let i = 1; i < breaks.length; i++) {
    if (!(breaks[i]! > breaks[i - 1]!)) throw new RangeError("breaks must be strictly ascending");
  }
}

/** A sequential or diverging scale from explicit breaks, or from equal-interval classes. */
export function numericScale(
  kind: "sequential" | "diverging",
  input: { breaks?: readonly number[]; classes?: ClassesSpec },
): NumericScale {
  if ((input.breaks === undefined) === (input.classes === undefined)) {
    throw new RangeError("give exactly one of breaks or classes");
  }
  const breaks = input.breaks ? [...input.breaks] : equalIntervalBreaks(input.classes!, kind);
  assertAscending(breaks);
  if (kind === "diverging") {
    if (!breaks.includes(0)) throw new RangeError("a diverging scale needs 0 as a class boundary");
    const negative = breaks.indexOf(0) + 1; // classes that end at or below zero
    const positive = breaks.length - breaks.indexOf(0);
    return { kind, breaks, colors: divergingColors(negative, positive), noData: NO_DATA };
  }
  return { kind, breaks, colors: rampAt(SEQUENTIAL, breaks.length + 1), noData: NO_DATA };
}

export function categoricalScale(categories: readonly string[]): CategoricalScale {
  if (categories.length < 1 || categories.length > CATEGORICAL.length) {
    throw new RangeError(`a categorical scale holds 1 to ${CATEGORICAL.length} categories`);
  }
  if (new Set(categories).size !== categories.length) throw new RangeError("categories must be unique");
  return { kind: "categorical", categories: [...categories], colors: CATEGORICAL.slice(0, categories.length), noData: NO_DATA };
}

/**
 * Signed label for a value. Diverging labels get a real minus and a plus, and 0 stays bare:
 * `−5`, `0`, `+15`. `units` (such as `%`) follows the number; a symbol joins without a space.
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

/** The tick labels a legend shows under a numeric ramp: one per break. */
export function breakLabels(scale: NumericScale, units?: string): string[] {
  return scale.breaks.map((b) => formatValue(b, scale, units));
}

/**
 * MapLibre paint expression for the fill colour. Missing or non-numeric values take the
 * no-data colour. Built only from the column name, numbers and palette hex values.
 */
export function colorExpression(column: string, scale: Scale): unknown[] {
  if (scale.kind === "categorical") {
    const pairs = scale.categories.flatMap((c, i) => [c, scale.colors[i]!]);
    return ["match", ["get", column], ...pairs, scale.noData];
  }
  const steps: unknown[] = ["step", ["get", column], scale.colors[0]!];
  scale.breaks.forEach((b, i) => steps.push(b, scale.colors[i + 1]!));
  return ["case", ["==", ["typeof", ["get", column]], "number"], steps, scale.noData];
}
