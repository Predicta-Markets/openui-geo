# openui-geo

[![ci](https://github.com/Predicta-Markets/openui-geo/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Predicta-Markets/openui-geo/actions/workflows/ci.yml)
[![nightly](https://github.com/Predicta-Markets/openui-geo/actions/workflows/nightly.yml/badge.svg?branch=main)](https://github.com/Predicta-Markets/openui-geo/actions/workflows/nightly.yml)
[![release](https://github.com/Predicta-Markets/openui-geo/actions/workflows/release.yml/badge.svg?branch=main)](https://github.com/Predicta-Markets/openui-geo/actions/workflows/release.yml)
[![docs-site](https://github.com/Predicta-Markets/openui-geo/actions/workflows/docs-site.yml/badge.svg?branch=main)](https://github.com/Predicta-Markets/openui-geo/actions/workflows/docs-site.yml)
[![npm](https://img.shields.io/npm/v/@levdex/openui-geo?label=npm)](https://www.npmjs.com/package/@levdex/openui-geo)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue.svg)](LICENSE)

Map components for [OpenUI](https://www.openui.com/) and the server behind them. Documentation: <https://openuigeo.levdex.io>.

- **`@levdex/openui-geo`** (npm): React map components an LLM can compose through OpenUI: `GeoMap`, vector, point, hexagon and raster layers, legends, layer control, time slider, scenario comparison, change and uncertainty layers, and a feature table.
- **`geo-server`** (one Docker image, one base URL): dataset registry and upload, vector and raster tiles, a read-only query API, projection registration, reference geographies, and the prompt fragment and tool definitions the host's LLM needs.

Host tools keep their own LLM, RAG and prompting. The model sends dataset IDs and short SQL, never geometry, and the components fetch tiles and data from geo-server.

![Map answer in chat](docs/design/mockups/map-answer-in-chat.png)

## Quick start

Start geo-server with a database and storage, then register a sample file:

```sh
curl -O https://openuigeo.levdex.io/quickstart/compose.yml
docker compose up -d
curl -O https://openuigeo.levdex.io/quickstart/kenya-counties.geojson
curl http://localhost:8080/v1/datasets -H "Authorization: Bearer demo-token" \
  -F kind=vector -F file=@kenya-counties.geojson
```

[Getting started](docs/integration.md) has the rest: drawing that file in a React app, and letting your model write the map.

## Try it from source

Clone the repository to run the example host app, which renders canned OpenUI Lang answers:

```sh
git clone https://github.com/Predicta-Markets/openui-geo.git
cd openui-geo
pnpm install
pnpm -C examples/host-app dev
```

To run geo-server and its dependencies (PostGIS and an S3 store) locally, use `cp .env.example .env && docker compose --profile app up`.
[CONTRIBUTING.md](CONTRIBUTING.md) has the full setup.

## Status

The package and the server image are released together (see [versioning](docs/versioning.md)). The badges at the top show the
state of `main`: `ci` runs on every push and pull request, `nightly` runs the full suites and the dependency audits each
night, `release` publishes the package and image, and `docs-site` deploys the documentation site.

## Contributing

Contributions are welcome: bug reports, fixes, docs and new components. Read [CONTRIBUTING.md](CONTRIBUTING.md) for how to set
up, what the checks are and how to open a pull request. The [threat model](docs/security.md) says what geo-server protects.

## Docs

- Host guides: [getting started](docs/integration.md), [use with OpenUI](docs/use-with-openui.md),
  [use in your app](docs/use-in-your-app.md), [use with agents](docs/use-with-agents.md), [storage](docs/storage.md),
  [geographies](docs/geographies.md), [projection contract](docs/projection-contract.md)
- Reference: [components](docs/components.md) (generated from the contract), [API](docs/api.md)
  (generated from the OpenAPI document), [LLM surface](docs/llm-surface.md), [tiles](docs/tiles.md),
  [server settings](server/README.md)
- Project: [design](docs/design.md) and [decisions](docs/decisions.md),
  [implementation plan](docs/implementation-plan.md), [mockups](docs/design/mockups/)

## Licence

MIT. See [LICENSE](LICENSE).
