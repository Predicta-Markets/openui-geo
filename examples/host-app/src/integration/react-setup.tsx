// Step 2 of docs/integration.md: merge the geo components into the host's OpenUI library, and
// render the model's answer inside a GeoProvider. Typechecked by `checks.sh ts` (examples/host-app).
import { Renderer, createLibrary } from "@openuidev/react-lang";
import { GeoProvider } from "@predicta-markets/openui-geo/core";
import { geoComponents } from "@predicta-markets/openui-geo/openui";

// The host's own components go in `components` next to the geo ones. GeoMap is the root,
// so the model's answer starts with `root = GeoMap(...)`.
export const library = createLibrary({
  components: [...geoComponents],
  root: "GeoMap",
});

export interface MapAnswerProps {
  /** geo-server's base URL, for example https://geo.example.com. */
  endpoint: string;
  /** The host's bearer token for geo-server. */
  token: string;
  /** The OpenUI Lang the model wrote. */
  response: string;
}

export function MapAnswer({ endpoint, token, response }: MapAnswerProps) {
  return (
    <GeoProvider endpoint={endpoint} token={token}>
      <Renderer response={response} library={library} />
    </GeoProvider>
  );
}
