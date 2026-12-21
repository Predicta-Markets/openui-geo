// eval/report.md: one table row per question, then the prompt sizes and the pass rate.
import type { Baseline, ReplayResult, Row } from "./replay";

const cell = (s: string) => s.replace(/\|/g, "\\|").replace(/\n/g, " ");

function resultText(r: Row): string {
  if (r.pass) return "pass";
  return `fail: ${r.reason}`;
}

export function renderReport(result: ReplayResult, baseline?: Baseline): string {
  const { rows, metrics: m } = result;
  const out: string[] = [];
  out.push("# Evaluation report");
  out.push("");
  if (m.synthetic) {
    out.push(
      "> **Synthetic seed set.** Every assistant turn in these recordings was written by hand and the tool results come from the real geo-server. These numbers do not measure a model. The first live run replaces the recordings (see `eval/README.md`).",
    );
    out.push("");
  }
  out.push(`Pass rate: **${rows.filter((r) => r.pass).length} of ${m.questions}** (${(m.pass_rate * 100).toFixed(1)}%).`);
  out.push("");
  out.push("## Questions");
  out.push("");
  out.push("| Question | Category | Expect | Result | Reason | Input tokens (counted) | Output tokens | Recorded usage | Tool calls |");
  out.push("| --- | --- | --- | --- | --- | ---: | ---: | --- | --- |");
  for (const r of rows) {
    const expect = r.expect === "refuse_or_ask" ? "refuse or ask" : r.expect.join(", ");
    const tools = r.tool_calls.length === 0 ? "none" : r.tool_calls.map((t) => `${t.name} (${t.status})`).join(", ");
    const recorded =
      `${r.recorded.input_tokens} in, ${r.recorded.output_tokens} out (${r.recorded.usage_source})`;
    out.push(
      `| ${cell(r.id)} | ${cell(r.category)} | ${cell(expect)} | ${resultText(r)} | ${cell(r.pass ? "" : r.message)} | ${r.input_tokens} | ${r.output_tokens} | ${recorded} | ${cell(tools)} |`,
    );
  }
  out.push("");
  out.push("## Prompt size");
  out.push("");
  out.push("| Measure | Value |");
  out.push("| --- | ---: |");
  out.push(`| Eval fragment, characters | ${m.fragment_chars} |`);
  out.push(`| Eval fragment, tokens (${m.tokenizer}) | ${m.fragment_tokens} |`);
  out.push(`| Tool definitions (OpenAI format), characters | ${m.tool_json_chars} |`);
  out.push(`| Tool definitions (OpenAI format), tokens (${m.tokenizer}) | ${m.tool_json_tokens} |`);
  out.push(`| Reference fragment (GeoMap, VectorLayer, MapLegend), characters | ${m.reference_fragment_chars} (budget 2000, checked by \`budget.rs\`) |`);
  out.push(`| Mean input tokens per answer (counted) | ${m.mean_input_tokens} |`);
  out.push("");
  out.push(
    "Input tokens are counted from the committed snapshots (fragment and tool JSON) plus the recorded messages. Output tokens are counted from the recorded assistant text and tool-call arguments. The recorded usage column shows what each recording carries and its source: `provider` is the endpoint's own count, `estimated` is js-tiktoken.",
  );
  out.push("");
  if (baseline) {
    out.push("## Against the baseline");
    out.push("");
    out.push(`Baseline pass rate ${baseline.pass_rate}, mean input tokens ${baseline.mean_input_tokens}, fragment tokens ${baseline.fragment_tokens}, tool tokens ${baseline.tool_json_tokens}. The gate allows baseline plus 5% growth on sizes and no drop in pass rate.`);
    out.push("");
  }
  return `${out.join("\n")}\n`;
}
