# openui-geo

Map components for [OpenUI](https://www.openui.com/) and the server behind them.

- **`@levdex/openui-geo`** (npm): React map components an LLM can compose through OpenUI: `GeoMap`, vector, point, hexagon and raster layers, legends, layer control, time slider, scenario comparison, change and uncertainty layers, and a feature table.
- **`geo-server`** (one Docker image, one base URL): dataset registry and upload, vector and raster tiles, a read-only query API, projection registration, reference geographies, and the prompt fragment and tool definitions the host's LLM needs.

Host tools keep their own LLM, RAG and prompting. The model sends dataset IDs and short SQL, never geometry, and the components fetch tiles and data from geo-server.

![Map answer in chat](docs/design/mockups/map-answer-in-chat.png)

## Quick start

Run the published geo-server image, then point a host app at it. The [integration guide](docs/integration.md)
has every step, with the code that the example host app typechecks.

```sh
docker pull ghcr.io/predicta-markets/geo-server:0.4.0
docker run --rm -p 127.0.0.1:8080:8080 \
  -v geo-server-data:/var/lib/geo-server \
  -e GEO_SERVER_TOKEN=levdex=<token> \
  -e GEO_DATABASE_URL=postgres://<user>:<password>@<host>:5432/<db> \
  -e GEO_TILE_SIGNING_SECRET=<random-secret> \
  ghcr.io/predicta-markets/geo-server:0.4.0
curl -s http://127.0.0.1:8080/health
```

Then install the package and merge its components into your OpenUI library:

```sh
pnpm add @levdex/openui-geo @openuidev/react-lang@1.3.0 zod@^4
```

The published Docker image and npm package names are pending (OUG-35 and the release cards); until then, build
from this repository as above.

## Status

Pre-release. Work is planned in Arya project OUG; see [docs/implementation-plan.md](docs/implementation-plan.md).

## Docs

- Host guides: [integration](docs/integration.md) (five steps), [use with OpenUI](docs/use-with-openui.md),
  [use in your app](docs/use-in-your-app.md), [use with agents](docs/use-with-agents.md), [storage](docs/storage.md),
  [geographies](docs/geographies.md), [projection contract](docs/projection-contract.md)
- Reference: [components](docs/components.md) (generated from the contract), [API](docs/api.md)
  (generated from the OpenAPI document), [LLM surface](docs/llm-surface.md), [tiles](docs/tiles.md),
  [server settings](server/README.md)
- Project: [design](docs/design.md) and [decisions](docs/decisions.md),
  [implementation plan](docs/implementation-plan.md), [mockups](docs/design/mockups/)

## Licence

MIT. See [LICENSE](LICENSE).
