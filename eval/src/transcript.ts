// Token counts for one recorded conversation. The input count is built from the committed snapshots
// (the fragment and the tool JSON) plus the rest of the recorded messages, so the gate does not rely on
// the usage a recording carries.
import type { ChatMessage, Recording } from "./recording";
import type { Snapshots } from "./snapshots";
import { countTokens } from "./tokens";

/** The system message is the fragment followed by the dataset briefs. Only the briefs are counted here. */
export function systemBriefs(content: string, fragment: string): string {
  return content.startsWith(fragment) ? content.slice(fragment.length) : content;
}

export function inputTokens(rec: Recording, snap: Snapshots): number {
  const rest = rec.messages
    .map((m: ChatMessage) => {
      if (m.role === "system") return systemBriefs(m.content ?? "", snap.fragment);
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
