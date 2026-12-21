// Token counts for one recorded conversation. The input count is built from the committed snapshots
// (the fragment and the tool JSON) plus the rest of the recorded messages, so the gate does not rely on
// the usage a recording carries.
import type { ChatMessage, Recording } from "./recording";
import type { Snapshots } from "./snapshots";
import { countTokens } from "./tokens";

/** Where the dataset briefs start in the system message the runner builds. */
export const BRIEFS_MARKER = "\nDatasets you can use. Refer to one by its ID:\n";

/**
 * The system message is the fragment followed by the dataset briefs. Only the briefs are counted here:
 * the fragment is counted from the committed snapshot, so the fragment the recording was made with is
 * cut off by the briefs marker, not by comparing it with the snapshot. A recording made with an older
 * fragment then still counts the current one exactly once.
 */
export function systemBriefs(content: string): string {
  const at = content.indexOf(BRIEFS_MARKER);
  return at === -1 ? "" : content.slice(at);
}

export function inputTokens(rec: Recording, snap: Snapshots): number {
  const rest = rec.messages
    .map((m: ChatMessage) => {
      if (m.role === "system") return systemBriefs(m.content ?? "");
      const calls = m.tool_calls ? JSON.stringify(m.tool_calls) : "";
      return `${m.content ?? ""}${calls}`;
    })
    .join("\n");
  return countTokens(snap.fragment) + countTokens(snap.toolsJson) + countTokens(rest);
}

/** Output tokens counted from the assistant's text and tool-call arguments in the recording. */
export function outputTokens(rec: Recording): number {
  return rec.messages
    .filter((m) => m.role === "assistant")
    .reduce((sum, m) => {
      const calls = (m.tool_calls ?? []).map((c) => c.function.arguments).join("\n");
      return sum + countTokens(`${m.content ?? ""}\n${calls}`);
    }, 0);
}
