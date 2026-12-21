// The evaluation's render page: `/eval/?lang=<OpenUI Lang>` draws one answer with the real geo components,
// so the eval's screenshots (eval/src/screenshot.ts) show what a host would show. It is served only
// when the path starts with /eval (see main.tsx). The data comes from geo-server at the endpoint in
// VITE_GEO_SERVER_URL, with the token in VITE_GEO_SERVER_TOKEN, when they are set.
import { Renderer, createLibrary } from "@openuidev/react-lang";
import { geoComponents } from "@levdex/openui-geo/openui";
import { GeoProvider } from "@levdex/openui-geo/core";

const library = createLibrary({ components: geoComponents, root: "GeoMap" });

export function EvalRender() {
  const lang = new URLSearchParams(window.location.search).get("lang") ?? "";
  const endpoint = import.meta.env.VITE_GEO_SERVER_URL ?? "http://localhost:8080";
  const token = import.meta.env.VITE_GEO_SERVER_TOKEN;
  return (
    <GeoProvider endpoint={endpoint} token={token}>
      <div id="eval-render" style={{ width: 900, margin: "16px auto", fontFamily: "system-ui, sans-serif" }}>
        <Renderer response={lang} library={library} />
      </div>
    </GeoProvider>
  );
}
