import { readFileSync } from "node:fs";
import { join } from "node:path";
import { countTokens } from "./tokens";

/** The committed prompt snapshots the replay counts from. Rust tests keep them equal to geo-server's output. */
export interface Snapshots {
  /** The eval fragment (`testdata/llm/eval-fragment.txt`). */
  fragment: string;
  /** The OpenAI-format tool JSON (`testdata/llm/eval-tools-openai.json`). */
  toolsJson: string;
  /** The reference fragment: GeoMap, VectorLayer, MapLegend (`testdata/llm/reference-fragment.txt`). */
  reference: string;
}

export function loadSnapshots(dir: string): Snapshots {
  const read = (name: string) => readFileSync(join(dir, name), "utf8");
  return {
    fragment: read("eval-fragment.txt"),
    toolsJson: read("eval-tools-openai.json"),
    reference: read("reference-fragment.txt"),
  };
}

export interface SnapshotSizes {
  fragment_chars: number;
  fragment_tokens: number;
  tool_json_chars: number;
  tool_json_tokens: number;
  reference_fragment_chars: number;
}

export function snapshotSizes(s: Snapshots): SnapshotSizes {
  return {
    fragment_chars: [...s.fragment].length,
    fragment_tokens: countTokens(s.fragment),
    tool_json_chars: [...s.toolsJson].length,
    tool_json_tokens: countTokens(s.toolsJson),
    reference_fragment_chars: [...s.reference].length,
  };
}
