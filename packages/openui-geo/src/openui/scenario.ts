// Scenario and period values, as the OpenUI schemas accept them. A scenario is a name (baseline,
// low, high or a named scenario); a period is a four-digit year or an ISO date. Both are strings
// here, so the model never sends a number where the tiles store a date (see core/scenario-source).
import { z } from "zod";

/** A scenario name: lower-case letters, digits, _ or -, starting with a letter. */
export const SCENARIO = /^[a-z][a-z0-9_-]{0,31}$/;
/** A period: a four-digit year, or an ISO date (YYYY-MM-DD). */
export const PERIOD = /^(\d{4}|\d{4}-\d{2}-\d{2})$/;

export const SCENARIO_NAME = z
  .string()
  .regex(SCENARIO, "Use a scenario name such as low, baseline, high or a named scenario");

export const PERIOD_VALUE = z.string().regex(PERIOD, "Use a four-digit year such as 2030, or a date such as 2030-06-01");
