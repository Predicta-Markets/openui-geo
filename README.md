# Open UI Geo

**Let your model answer with a map.** Open UI Geo adds map components to [OpenUI](https://www.openui.com/), and one server behind
them. Your model picks a dataset and writes a few lines. The components fetch the tiles and draw the map.

<!-- github-only -->
[Documentation](https://openuigeo.levdex.io) | [Getting started](https://openuigeo.levdex.io/docs/integration/) | [Components](https://openuigeo.levdex.io/docs/components/) | [npm](https://www.npmjs.com/package/@levdex/openui-geo)

[![ci](https://github.com/Predicta-Markets/openui-geo/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Predicta-Markets/openui-geo/actions/workflows/ci.yml)
[![nightly](https://github.com/Predicta-Markets/openui-geo/actions/workflows/nightly.yml/badge.svg?branch=main)](https://github.com/Predicta-Markets/openui-geo/actions/workflows/nightly.yml)
[![release](https://github.com/Predicta-Markets/openui-geo/actions/workflows/release.yml/badge.svg?branch=main)](https://github.com/Predicta-Markets/openui-geo/actions/workflows/release.yml)
[![docs-site](https://github.com/Predicta-Markets/openui-geo/actions/workflows/docs-site.yml/badge.svg?branch=main)](https://github.com/Predicta-Markets/openui-geo/actions/workflows/docs-site.yml)
[![npm](https://img.shields.io/npm/v/@levdex/openui-geo?label=npm)](https://www.npmjs.com/package/@levdex/openui-geo)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue.svg)](LICENSE)

<a href="https://openuigeo.levdex.io">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/design/examples/schematic-dark.png">
  <img src="docs/design/examples/schematic-light.png" alt="How it works: a question goes to your model, which reads what data geo-server has and what OpenUI's library can draw. It answers in OpenUI Lang, and OpenUI's renderer draws the map layers with tiles and rows from geo-server.">
</picture>
</a>

## What is in it
<!-- /github-only -->

- **[`@levdex/openui-geo`](https://www.npmjs.com/package/@levdex/openui-geo)**, an npm package for your app: React map components
  that a model can compose through OpenUI. It has the map, its layers and legends, controls such as a time slider and
  scenario comparison, and a feature table.
- **`geo-server`**, one Docker image next to your data: a registry that gives each file an ID, vector and raster tiles,
  read-only SQL, place boundaries with roll-ups and weighted crosswalks between geographies, checks for forecasts you computed, and the prompt and tools your model needs.

You keep your own model, retrieval and prompts. The model only sends dataset IDs and short SQL, never coordinates or raw rows.

<!-- github-only -->
## What the model can draw

<table>
<tr>
<td width="50%" valign="top">
<a href="docs/components.md#vectorlayer"><img src="docs/design/examples/component-VectorLayer.png" alt="Areas"></a><br>
<b>Areas</b><br>
Kenya's counties by population density
</td>
<td width="50%" valign="top">
<a href="docs/components.md#rasterlayer"><img src="docs/design/examples/component-RasterLayer.png" alt="Raster grid"></a><br>
<b>Raster grid</b><br>
Population per square kilometre
</td>
</tr>
<tr>
<td width="50%" valign="top">
<a href="docs/components.md#pointlayer"><img src="docs/design/examples/component-PointLayer.png" alt="Points"></a><br>
<b>Points</b><br>
Towns sized by population
</td>
<td width="50%" valign="top">
<a href="docs/components.md#hexlayer"><img src="docs/design/examples/component-HexLayer.png" alt="Hexagons"></a><br>
<b>Hexagons</b><br>
Points summed into cells
</td>
</tr>
<tr>
<td width="50%" valign="top">
<a href="docs/components.md#changelayer"><img src="docs/design/examples/component-ChangeLayer.png" alt="Change"></a><br>
<b>Change</b><br>
Growth between two years, projected
</td>
<td width="50%" valign="top">
<a href="docs/components.md#timeslider"><img src="docs/design/examples/component-TimeSlider.png" alt="Time slider"></a><br>
<b>Time slider</b><br>
Observed and projected years
</td>
</tr>
</table>

Real renders of the components. The basemap is left out so the data is easy to read, and projected values are illustrative.
[Every component](docs/components.md) has its own picture and example.
<!-- /github-only -->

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

<!-- github-only -->
## Find your guide

| You want to | Read |
| --- | --- |
| See a first map on screen | [Getting started](docs/integration.md) |
| Add maps to an OpenUI app | [Use with OpenUI](docs/use-with-openui.md) |
| Put a map in a React app, with no model | [Use in your app](docs/use-in-your-app.md) |
| Give Claude, an OpenAI-compatible model or an MCP client geo tools | [Use with agents](docs/use-with-agents.md) |
| Map your own GeoParquet or GeoTIFF | [Vector and raster maps](docs/vector-and-raster-maps.md) |
| Show a forecast beside real data | [Projection contract](docs/projection-contract.md) |
| Match place names to boundaries | [Geographies](docs/geographies.md) |

Reference: [components](docs/components.md), [API](docs/api.md), [LLM surface](docs/llm-surface.md), [storage](docs/storage.md),
[tiles](docs/tiles.md), [security](docs/security.md) and [server settings](server/README.md).
<!-- /github-only -->

## Try it from source

Clone the repository to run the example host app, which renders canned OpenUI Lang answers:

```sh
git clone https://github.com/Predicta-Markets/openui-geo.git
cd openui-geo
pnpm install
pnpm -C examples/host-app dev
```

To run geo-server and its dependencies (PostGIS and an S3 store) locally, use `cp .env.example .env && docker compose --profile app up geo-server`.
[CONTRIBUTING.md](CONTRIBUTING.md) has the full setup.

<!-- github-only -->
## Contributing

Bug reports, fixes, docs and new components are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains how to set up, what the
checks are and how to open a pull request. The [design](docs/design.md) and the [decisions](docs/decisions.md) say why things are
the way they are.

To report a vulnerability, see [SECURITY.md](SECURITY.md).

The package and the server image are released together under one version ([versioning](docs/versioning.md)).
<!-- /github-only -->

## Licence

MIT. See [LICENSE](LICENSE).
