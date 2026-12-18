# Host app example

A chat-like page that shows how a host uses openui-geo. It merges `geoComponents` into an OpenUI
library, wraps the page in `GeoProvider`, and plays canned OpenUI Lang answers from `fixtures/` through
OpenUI's Renderer, one line at a time. Use it to see every component without a model, and as QA for
the screens in `docs/design/mockups/`.

## Integrating openui-geo: the five steps

These are the steps from `docs/design.md`, with the file in this example that does each one.

1. **Run geo-server** with an object-storage bucket and, optionally, a PostGIS database. The local
   stack (`docker compose up -d`) does this. See `.env.example` for the settings.
2. **Install the package and add its components** to the host's OpenUI library, then wrap the app in
   `GeoProvider`. Here: `src/library.ts` (`geoLibrary({ root })`) and `src/App.tsx` (`GeoProvider`).
3. **Upload or register files**: `POST /v1/datasets` returns a dataset ID. Here: `scripts/seed.sh` does
   this for the three sample files in `testdata/` and writes the IDs to `fixtures/datasets.json`.
4. **Add geo-server's prompt fragment and tool definitions** to the host's system prompt and tool list
   (or connect its MCP endpoint). This example has no model, so it skips this step. Live mode
   (below) shows where the prompt goes.
5. **The host's LLM calls geo-server tools**, gets dataset IDs back, and streams OpenUI Lang that names
   them. The components fetch tiles and data from geo-server. Here: `fixtures/*.openui` plays that
   stream, and `src/stream.ts` feeds it line by line.

## Run it

```sh
cp .env.example .env            # at the repo root: set GEO_SERVER_TOKEN
docker compose up -d            # the stack; wait for rustfs-init to exit 0
sh scripts/seed.sh              # uploads testdata/ and registers the three sample datasets
cd examples/host-app
pnpm install
pnpm dev                        # http://localhost:5173
```

Open `http://localhost:5173` and pick an answer. "Replay" streams it again. `?qa` opens the OUG-11
loading and error views instead.

The seed writes `fixtures/datasets.json` (name to ID). That file is local to each machine and is
gitignored. The committed `fixtures/datasets.example.json` holds stub IDs, which the screens use.
Each seed run registers the datasets again under new IDs, unless `datasets.json` already names a
dataset that geo-server still has. Duplicates on a dev server are harmless.

## Environment variables

| Variable | Where | Purpose |
| --- | --- | --- |
| `GEO_SERVER_TOKEN` | `.env`, read by `scripts/seed.sh` | The bearer token geo-server checks on every `/v1` route. The seed fails without it. |
| `GEO_SERVER_URL` | seed, shell | Where the seed uploads. Default `http://localhost:8080`. |
| `VITE_GEO_SERVER_URL` | Vite dev server | Where the `/v1` proxy forwards. Default `http://localhost:8080`. The page itself calls its own origin. |
| `VITE_GEO_TOKEN` | Vite, built into the page | Bearer token the page sends. See the warning below. |
| `GEO_CORS_ORIGINS` | geo-server | Set to `http://localhost:5173` so the browser can load tiles. |
| `VITE_LLM_BASE_URL`, `VITE_LLM_MODEL` | Vite, built into the page | Turn on live mode (below). Off unless both are set. |

**Tiles need CORS.** The page calls `/v1` through the Vite proxy, so those calls are same-origin. Tile
and raster URLs in TileJSON are absolute (they come from `GEO_PUBLIC_URL`), so the browser loads them
from geo-server directly. Set `GEO_CORS_ORIGINS=http://localhost:5173` for that. CORS is off by default.

> **Warning.** `VITE_GEO_TOKEN` is compiled into the browser bundle. Anyone who opens the page can read
> it. Use it only for a local example, with a token you can revoke, and never deploy this app with a
> real token. A production host should keep the token on its own server and proxy `/v1` from there.

## Live mode (optional, off by default)

Set `VITE_LLM_BASE_URL` (any OpenAI-compatible endpoint, for example vLLM) and `VITE_LLM_MODEL`. A prompt
box appears under the answers. It fetches the system prompt from `GET /v1/llm/prompt`, streams the
model's answer from `/chat/completions`, and renders it as it arrives. The tests never use it.

## Screens (Playwright)

```sh
pnpm -C examples/host-app exec playwright install chromium   # once per machine
pnpm -C examples/host-app e2e
```

The spec opens every answer, takes a screenshot, and writes `test-results/screens/compare.html`, which
places each screen next to its mockup from `docs/design/mockups/`. Every request is answered by the
spec or stubbed: nothing reaches geo-server, a model or the network. A request the spec does not answer
fails the test.

Chromium needs shared libraries from the system, such as `libatk-bridge-2.0-0`, `libxkbcommon0` and
`libatspi2.0-0` on Debian and Ubuntu. Playwright's `--with-deps` installs them with apt as root. The CI
runner has no sudo, so the image that runs the e2e job must already have them. Vector tiles in the
screens are empty (the spec serves no geometry), so the screens show the basemap, the legend and the
layer styling, not the ward shapes. Checking the drawn map against real data needs a seeded stack.

## Tests

```sh
pnpm -C examples/host-app test --run
```

`src/fixtures.test.ts` checks every fixture parses with no errors, uses only registered components,
passes no number arrays as data, and streams to its root. `src/render.test.tsx` renders each fixture in
jsdom with MapLibre and deck.gl stubbed, and fails on any error or alert.

## Layout

- `fixtures/*.openui`: canned answers, one per component plus `m1-answer`. Dataset names are tokens,
  `{{dataset:wards_sample}}`, resolved from `datasets.json` (or the example).
- `src/fixtures.ts`: the picker manifest, the token resolver and the mockup each answer should match.
- `src/App.tsx`: the chat page and picker. `src/stream.ts`: the line-by-line stream.
- `src/live.ts`: live mode, loaded only when its variables are set.
- `src/qa.tsx`: the OUG-11 loading and error views (`?qa`).
- `e2e/screens.spec.ts`: the screens and `compare.html`.
