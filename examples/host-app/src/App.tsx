import { GeoProvider } from "@predicta-markets/openui-geo/core";
import { Renderer } from "@openuidev/react-lang";
import { lazy, Suspense, useMemo, useState } from "react";
import { FIXTURES, fixtureById, fixtureLines, type FixtureInfo } from "./fixtures";
import { libraryFor } from "./library";
import { useStreamedResponse } from "./stream";

/** Milliseconds between streamed lines. Short enough to feel live, long enough to see each step. */
const LINE_DELAY_MS = 350;

/** Live mode is off unless both LLM variables are set. The module is loaded only then. */
const LIVE_ENABLED = Boolean(import.meta.env.VITE_LLM_BASE_URL && import.meta.env.VITE_LLM_MODEL);
const LivePanel = LIVE_ENABLED ? lazy(() => import("./live").then((m) => ({ default: m.LivePanel }))) : null;

/** geo-server is called on the page's own origin: `/v1` is proxied to it in dev (see vite.config.ts). */
const ENDPOINT = "";

export function App() {
  const [fixtureId, setFixtureId] = useState(FIXTURES[0]!.id);
  const [run, setRun] = useState(0);
  const fixture = fixtureById(fixtureId);

  return (
    <GeoProvider endpoint={ENDPOINT} token={import.meta.env.VITE_GEO_TOKEN || undefined}>
      <div className="page">
        <header className="bar">
          <strong>Data workspace</strong>
          <span className="crumb">/ Canned answers</span>
        </header>
        <div className="picker">
          <label>
            Answer{" "}
            <select value={fixtureId} onChange={(e) => setFixtureId(e.target.value)} aria-label="Fixture">
              {FIXTURES.map((f) => (
                <option key={f.id} value={f.id}>
                  {f.title}
                </option>
              ))}
            </select>
          </label>
          <button type="button" onClick={() => setRun((n) => n + 1)}>
            Replay
          </button>
        </div>
        <Thread key={`${fixtureId}:${run}`} fixture={fixture} />
        {LivePanel && (
          <Suspense fallback={null}>
            <LivePanel library={libraryFor("GeoMap")} />
          </Suspense>
        )}
      </div>
    </GeoProvider>
  );
}

function Thread({ fixture }: { fixture: FixtureInfo }) {
  const [errors, setErrors] = useState<string[]>([]);
  const lines = useMemo(() => {
    try {
      return fixtureLines(fixture.id);
    } catch (err) {
      setErrors([String(err instanceof Error ? err.message : err)]);
      return [];
    }
  }, [fixture.id]);
  const { response, done } = useStreamedResponse(lines, LINE_DELAY_MS);
  const library = libraryFor(fixture.root);

  return (
    <main className="thread" aria-label="Chat">
      <div className="bubble user">{fixture.prompt}</div>
      <section
        className="answer"
        data-fixture={fixture.id}
        data-mockup={fixture.mockup ?? ""}
        data-done={done ? "true" : "false"}
      >
        <div className="render">
          <Renderer
            response={response}
            library={library}
            isStreaming={!done}
            onError={(list) => setErrors(list.map((e) => e.message))}
          />
        </div>
        {errors.length > 0 && (
          <ul className="errors" role="alert">
            {errors.map((message) => (
              <li key={message}>{message}</li>
            ))}
          </ul>
        )}
      </section>
    </main>
  );
}
