import { useEffect, useState } from "react";

/**
 * Replays lines the way a model streams them: each line is appended to what came before, with a
 * pause between lines. `emit` gets the text so far. Stops early when the signal aborts.
 */
export async function streamLines(
  lines: readonly string[],
  emit: (soFar: string) => void,
  delayMs: number,
  signal: AbortSignal,
): Promise<void> {
  for (let i = 1; i <= lines.length; i++) {
    if (signal.aborted) return;
    emit(lines.slice(0, i).join("\n"));
    if (i < lines.length) await pause(delayMs, signal);
  }
}

function pause(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal.aborted) return resolve();
    const timer = setTimeout(resolve, ms);
    signal.addEventListener("abort", () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

/** The streamed response for a run. `done` turns true after the last line. */
export function useStreamedResponse(lines: readonly string[], delayMs: number): { response: string; done: boolean } {
  const [state, setState] = useState({ response: "", done: false });

  useEffect(() => {
    const controller = new AbortController();
    setState({ response: "", done: false });
    void streamLines(lines, (response) => setState({ response, done: false }), delayMs, controller.signal).then(() => {
      if (!controller.signal.aborted) setState((s) => ({ ...s, done: true }));
    });
    return () => controller.abort();
  }, [lines, delayMs]);

  return state;
}
