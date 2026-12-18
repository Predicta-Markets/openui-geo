// The band expression rules, shared by the OpenUI schema and anything that sends one. They mirror
// geo-server's `validate_expression` (server/crates/geo-server/src/raster.rs): band references
// `b` plus digits, numbers with an optional fraction that has digits, `+ - * / ( )`, and spaces.
// Doubled `*` or `/` are refused because the evaluator reads them as power or floor division.
// Keep this file and the server in step; the tests in raster-expression.test.ts and the schema
// tests run one set of valid and invalid expressions against both.

/** The longest band expression, in bytes (geo-server's MAX_EXPRESSION_LEN). */
export const MAX_EXPRESSION_LEN = 200;

const SPACE = /[ \t\n\f\r]/;
const OPERATORS = new Set(["+", "-", "*", "/", "(", ")"]);
const DIGIT = /[0-9]/;

/** The problem with a band expression, or undefined when it is valid. */
export function bandExpressionProblem(value: string): string | undefined {
  if (new TextEncoder().encode(value).length > MAX_EXPRESSION_LEN) return "Expression is too long.";
  const token = "Expression contains a token that is not allowed.";
  let i = 0;
  let tokens = 0;
  while (i < value.length) {
    const c = value[i]!;
    if (SPACE.test(c)) {
      i += 1;
      continue;
    }
    if (c === "b") {
      const end = digitsEnd(value, i + 1);
      if (end === i + 1) return token;
      i = end;
    } else if (DIGIT.test(c)) {
      let end = digitsEnd(value, i);
      if (value[end] === ".") {
        const fracEnd = digitsEnd(value, end + 1);
        if (fracEnd === end + 1) return token;
        end = fracEnd;
      }
      i = end;
    } else if (OPERATORS.has(c)) {
      i += 1;
    } else {
      return token;
    }
    tokens += 1;
  }
  if (tokens === 0) return "Expression is empty.";
  const compact = value.replace(/[ \t\n\f\r]/g, "");
  if (compact.includes("**") || compact.includes("//")) return token;
  return undefined;
}

/** Whether a band expression is valid. */
export function isValidBandExpression(value: string): boolean {
  return bandExpressionProblem(value) === undefined;
}

function digitsEnd(value: string, from: number): number {
  let i = from;
  while (i < value.length && DIGIT.test(value[i]!)) i += 1;
  return i;
}
