# openui-geo

Map components for [OpenUI](https://www.openui.com/) and the server behind them.

- **`@predicta-markets/openui-geo`** (npm): React map components an LLM can compose through OpenUI: `GeoMap`, vector, point, hexagon and raster layers, legends, layer control, time slider, scenario comparison, change and uncertainty layers, and a feature table.
- **`geo-server`** (one Docker image, one base URL): dataset registry and upload, vector and raster tiles, a read-only query API, projection registration, reference geographies, and the prompt fragment and tool definitions the host's LLM needs.

Host tools keep their own LLM, RAG and prompting. The model sends dataset IDs and short SQL, never geometry, and the components fetch tiles and data from geo-server.

![Map answer in chat](docs/design/mockups/map-answer-in-chat.png)

## Status

Pre-release. Work is planned in Arya project OUG; see [docs/implementation-plan.md](docs/implementation-plan.md).

## Docs

- [Design](docs/design.md) and [decisions](docs/decisions.md)
- [Implementation plan](docs/implementation-plan.md)
- [Mockups](docs/design/mockups/)

## Licence

MIT. See [LICENSE](LICENSE).
