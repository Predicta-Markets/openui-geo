# Contributing to openui-geo

Thanks for helping. This repository holds the `@levdex/openui-geo` npm package (map components for OpenUI) and geo-server (the
Rust server behind them). Bug reports, fixes, docs and new components are all welcome. For anything bigger than a small fix,
open an issue first so we can agree on the approach before you write code.

The project is licensed under the [MIT licence](LICENSE). By contributing, you agree that your contribution is released under it.
Everyone taking part is expected to follow the [code of conduct](CODE_OF_CONDUCT.md).

## Read this first

- [docs/decisions.md](docs/decisions.md) wins over the design. Then [docs/design.md](docs/design.md).
- [CLAUDE.md](CLAUDE.md) lists the six rules that tests enforce, and the repository layout. In short:
  1. The model never emits geometry or raw rows. Component data props are a dataset ID or a SQL string.
  2. geo-server never computes projections. Hosts do; the server only validates and registers them.
  3. Model-written SQL runs read-only through the one guarded function in `server/crates/geo-query`.
  4. `packages/openui-geo/src/core` never imports `@openuidev/*`. OpenUI registration lives in `src/openui`.
  5. The component Zod schemas are a public contract. A change to `contract/` needs a changeset, and a breaking change is a major version.
  6. Controls (time slider, scenario compare, layer control, filters) never call the LLM.
- UI work matches the mockups in [docs/design/mockups/](docs/design/mockups/). UI copy is sentence case, in plain words, with no emoji.
  Projected values always look different from observed ones (dashed outline and a "Projected" tag).

## Set up

You need Node 22 or later with [pnpm](https://pnpm.io) (the version is pinned in `package.json`; `corepack enable` picks it up).
For the server you also need a Rust toolchain, and for the raster sidecar [uv](https://docs.astral.sh/uv/). Docker runs PostGIS and
the S3 store.

```sh
git clone https://github.com/Predicta-Markets/openui-geo.git
cd openui-geo
pnpm install
```

### Work on the package or the docs

```sh
pnpm -C examples/host-app dev      # the example host app, with canned OpenUI Lang answers
pnpm -C apps/docs dev              # the documentation site, at http://localhost:3000
```

### Work on geo-server

```sh
cp .env.example .env
docker compose up -d               # PostGIS and the S3 store. For geo-server too: docker compose --profile app up -d geo-server
cargo run --manifest-path server/Cargo.toml -- migrate
cargo run --manifest-path server/Cargo.toml -- serve
curl -s http://localhost:8080/health
```

[server/README.md](server/README.md) lists every setting. The raster sidecar is in `server/raster/`; run its checks with `uv`
(see below). Tests never call a model or the network.

## Check your change

Run the checks for the part you changed. They are the same checks CI runs on a pull request, and they look only at files that differ from `origin/main`:

```sh
sh .arya/checks.sh ts          # lint, typecheck and unit tests for packages/, examples/ and apps/
sh .arya/checks.sh contract    # the component schema snapshot must match the code
sh .arya/checks.sh rust        # cargo fmt, clippy and tests for the crates you changed (needs PostGIS and S3 from compose)
sh .arya/checks.sh python      # ruff, mypy and pytest for server/raster
sh .arya/checks.sh docs        # Markdown links to files in the repository resolve
```

The full TypeScript suites, as CI runs them on `main`:

```sh
pnpm -r --if-present lint
pnpm -r --if-present typecheck
pnpm -r --if-present test -- --run
pnpm -C packages/openui-geo schema:check   # contract/components.schema.json matches the Zod schemas
pnpm -C packages/openui-geo docs:check     # generated docs (components, API, guide snippets) are up to date
```

Some docs are generated from the code. If `docs:check` or `schema:check` fails, regenerate with the matching script in
`packages/openui-geo/package.json` and commit the result.

## What the CI workflows do

The badges in the [README](README.md) show the state of `main`. The workflows are in `.github/workflows/`:

| Workflow | When | What it checks |
| --- | --- | --- |
| `ci` | Every pull request and push to `main` | TypeScript, contract, evaluation replay, Rust (with PostGIS and S3), Python sidecar, docs links |
| `nightly` | Every night | The full suites, and dependency advisories for Rust, Node and Python |
| `docs-site` | Pull requests and pushes to `main` that touch `docs/`, `apps/docs/` or the README | Builds the documentation site; deploys it to https://openuigeo.levdex.io on `main` |
| `release` | Push to `main` | Dry run on pull requests; on `main`, publishes the package, the image and a GitHub release when a "Version packages" pull request merges |

## Make a pull request

1. Branch from `main`.
2. Make your change, with tests. A bug fix starts with a test that fails.
3. Use [conventional commits](https://www.conventionalcommits.org/) with a scope, for example `fix(legend): gap between ramp labels` or `feat(layers): hex layer`.
4. If your change affects the published package or the contract, add a changeset: `pnpm changeset`. Choose `major` for a breaking schema change,
   `minor` for a new component or optional prop, and `patch` for a fix. Maintainers merge the generated "Version packages" pull request to release; you do not bump versions yourself.
5. If you add a page to `docs/`, list it in the `nav` (or `repoOnly`) list in `apps/docs/scripts/sync-content.mjs`. [docs/docs-site.md](docs/docs-site.md) explains.
6. Open the pull request and wait for CI. The [pull request template](.github/PULL_REQUEST_TEMPLATE.md) asks what changed and why, and how you checked it.

## Rules for dependencies and data

- Dependencies must be MIT, BSD, Apache-2.0 or ISC licensed.
- Never add GADM data. It is not licensed for redistribution.
- Database changes are new sqlx migrations in `server/migrations/`. Never edit an old migration.
- Keep test fixtures small. They live in `testdata/`.

## Questions

Open an issue (there are templates for bug reports and feature requests), or read the [documentation](https://openuigeo.levdex.io).
