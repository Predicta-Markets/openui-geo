// The FeatureTable registration: props schema, runtime checks and the render.
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { DATASET_ID, FeatureTable, type FeatureTableColumn } from "../core";

const identifier = z
  .string()
  .regex(/^[A-Za-z_][A-Za-z0-9_]*$/, "must be a plain column name: letters, digits and underscores")
  .describe("A plain column name: letters, digits and underscores, starting with a letter or underscore");

const column = z.object({
  name: identifier.describe("Column in the rows. Shown in this order."),
  label: z.string().optional().describe("Header text. Defaults to the column name."),
  format: z
    .enum(["text", "number", "percent", "signed percent", "range"])
    .optional()
    .describe(
      "text (default), number (1,234), percent (a fraction: 0.41 shows as 41%), signed percent (a fraction, +41% or −5%, in a strong colour), or range (low – high, read from this column and highField)",
    ),
  highField: identifier
    .optional()
    .describe("For format range: the column with the high end. It must be another listed column, and it is not shown on its own."),
  projected: z
    .boolean()
    .optional()
    .describe("True for a projected value: the header gets a dashed outline and a Projected tag."),
});

export const featureTableProps = z.object({
  dataset: z
    .string()
    .regex(DATASET_ID)
    .optional()
    .describe("Dataset ID (ds_ and lowercase letters, digits or underscores). Read as rows; also the dataset the rows link to. Give dataset or query, or both."),
  query: z
    .string()
    .optional()
    .describe("Read-only SELECT over the datasets, as written. The query does its own ORDER BY and LIMIT. Give dataset or query, or both. Never a list of coordinates."),
  columns: z
    .array(column)
    .min(1)
    .describe("Columns to show, in order. Only listed columns are read from the rows."),
  sortBy: identifier
    .optional()
    .describe("Column to sort by, largest first. It must be one of the listed columns."),
  idField: identifier
    .optional()
    .describe(
      "Feature id column. Rows link to map features through it. Query tables default to feature_id, then id; dataset tables need it set. Without it the rows show but do not link.",
    ),
  limit: z
    .number()
    .int()
    .min(1)
    .max(100)
    .optional()
    .describe("Rows to show, 1 to 100. Default 10."),
});

/**
 * Checks that the schema's refinements can't express in JSON Schema: dataset or query is
 * required, sortBy and every highField must name a listed column. Returns readable problems.
 */
export function featureTableProblems(p: {
  dataset?: string;
  query?: string;
  columns?: FeatureTableColumn[];
  sortBy?: string;
}): string[] {
  const problems: string[] = [];
  if (p.dataset === undefined && p.query === undefined) {
    problems.push("A table needs a dataset, a query, or both.");
  }
  const names = new Set((p.columns ?? []).map((c) => c.name));
  if (p.sortBy !== undefined && !names.has(p.sortBy)) {
    problems.push(`sortBy "${p.sortBy}" must be one of the listed columns.`);
  }
  for (const c of p.columns ?? []) {
    if (c.highField !== undefined && !names.has(c.highField)) {
      problems.push(`highField "${c.highField}" must be one of the listed columns.`);
    }
  }
  return problems;
}

/** Props with the refinements that apply at runtime (see featureTableProblems). */
export const featureTableSchema = featureTableProps.superRefine((p, ctx) => {
  for (const message of featureTableProblems(p)) ctx.addIssue({ code: "custom", message, path: [] });
});

export function defineFeatureTable() {
  return defineComponent({
    name: "FeatureTable",
    description:
      "A table of numbers behind a map: a dataset or a SQL query, with formatted columns, sorted and limited (10 rows by default). Rows link to the map features of the same dataset in the same answer: hovering one highlights the other. A click on a map feature sends the action geo.select: event.type is \"geo.select\" and event.params is {dataset, feature_id, period?, scenario?}, with period and scenario absent until those controls exist.",
    props: featureTableSchema,
    component: ({ props }) => {
      const problems = featureTableProblems(props as Parameters<typeof featureTableProblems>[0]);
      if (problems.length > 0) {
        return createElement(
          "div",
          {
            role: "alert",
            style: { border: "1px solid #e5e7eb", borderRadius: 12, padding: 16, color: "#991b1b", background: "#fff" },
          },
          createElement("strong", null, "This table cannot be shown"),
          createElement(
            "ul",
            null,
            problems.map((p) => createElement("li", { key: p }, p)),
          ),
        );
      }
      return createElement(FeatureTable, {
        dataset: props.dataset,
        query: props.query,
        linkDataset: props.dataset,
        columns: props.columns,
        sortBy: props.sortBy,
        idField: props.idField,
        limit: props.limit,
      });
    },
  });
}
