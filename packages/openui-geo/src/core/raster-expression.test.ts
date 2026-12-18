import { describe, expect, it } from "vitest";
import { MAX_EXPRESSION_LEN, bandExpressionProblem, isValidBandExpression } from "./raster-expression";
import { INVALID_EXPRESSIONS, VALID_EXPRESSIONS } from "./raster-expression.cases";

describe("isValidBandExpression", () => {
  it("accepts band references, numbers, operators and parentheses", () => {
    for (const e of VALID_EXPRESSIONS) expect(isValidBandExpression(e), e).toBe(true);
  });

  it("rejects doubled operators, bare or dangling tokens, empty input and foreign text", () => {
    for (const e of INVALID_EXPRESSIONS) expect(isValidBandExpression(e), JSON.stringify(e)).toBe(false);
  });

  it("rejects a 201-character expression and accepts one of exactly 200", () => {
    const at = "b1+" + "1".repeat(MAX_EXPRESSION_LEN - 3);
    expect(at.length).toBe(MAX_EXPRESSION_LEN);
    expect(isValidBandExpression(at)).toBe(true);
    expect(isValidBandExpression(at + "1")).toBe(false);
    expect(bandExpressionProblem(at + "1")).toBe("Expression is too long.");
  });

  it("names the empty case and the token case differently", () => {
    expect(bandExpressionProblem("")).toBe("Expression is empty.");
    expect(bandExpressionProblem("x1")).toContain("not allowed");
  });
});
