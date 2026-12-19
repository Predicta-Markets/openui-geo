// The band expressions the core and the OpenUI schema must agree on. Both test files run these.
import { MAX_EXPRESSION_LEN } from "./raster-expression";

export const VALID_EXPRESSIONS = ["(b2-b1)/(b2+b1)", "b1 * 0.5", "b1", "b12 + 1.25", "(b1)", " b1 ", "2*b1-3/4"];

export const INVALID_EXPRESSIONS = [
  "b1**2",
  "b1//2",
  "b",
  "b1.",
  "1.",
  "",
  "   ",
  "x1",
  "https://example.test/x",
  "b1 + c2",
  "b1 b1 $",
  "a".repeat(MAX_EXPRESSION_LEN + 1),
];
