# Versioning and releases

`@levdex/openui-geo` (the package) and geo-server (the image) ship from one release. This
page says which version a host can rely on, what a release does, and what a person must set up
before the first one.

## Contract version

The contract version is the package version's **major.minor**. Version `0.1.4` speaks contract
`0.1`, and `0.2.0` speaks contract `0.2`.

- A breaking change to a component schema in `packages/openui-geo/contract/` is a **major** bump.
- A compatible addition (a new component, a new optional prop) is a **minor** bump, which moves the
  contract version as well.
- A fix that leaves the schema alone is a **patch** bump and keeps the contract version.

The contract version is in four places, and they must agree:

| Where | What it is |
| --- | --- |
| `packages/openui-geo/package.json` `version` | The source of truth. |
| `packages/openui-geo` `CONTRACT_VERSION` (`src/core/version.ts`) | Derived from `package.json` when the package is built and tested. Not hand-edited. |
| `server/crates/geo-llm/src/lib.rs` `CONTRACT_VERSION` | Major.minor, written by `scripts/sync-contract-version.mjs` on every version bump. `server/crates/geo-llm/tests/contract.rs` fails when it drifts. |
| `GET /v1/version` `contract_version` | What geo-server reports. It is the same value as the Rust constant. |

`GET /v1/version` also returns `version` (the server crate version) and `git_sha`. The server crate's
`Cargo.toml` version is not the release version, so the image tag comes from the release, not from
`Cargo.toml`.

## Version mismatch

`GeoProvider` reads `GET /v1/version` once per endpoint, however many providers are mounted. When the
server's `contract_version` differs from the package's in major.minor:

- `console.warn` is called once for that endpoint.
- `useContractMismatch()` returns `{ server, expected }`.
- `<ContractVersionNotice />` shows "This map server speaks contract X; this package expects Y."

When the versions match, nothing is shown. A failed call (network error, or 401 because the host
has no token yet) is silent, so a host behind auth is not warned about a server it cannot ask.
A failed call is not remembered: the next `GeoProvider` for that endpoint checks again.

A mismatch usually means the host's package and geo-server come from different releases. Upgrade the
side that is behind.

## Releases

Changes that affect the package carry a changeset (`.changeset/*.md`, written with `pnpm changeset`).
Releases are driven by `.github/workflows/release.yml`, which runs on every push to `main`.

1. **Version packages.** While changesets are pending, `changesets/action` opens or updates a
   "Version packages" PR. Its `version` step runs `changeset version` and then
   `scripts/sync-contract-version.mjs`, so the PR carries the new package version, the changelog and
   the server's `CONTRACT_VERSION`.
2. **Publish.** Merging that PR runs the publish job. It runs `pnpm run release` (build, then
   `changeset publish`), which publishes `@levdex/openui-geo` to npm with provenance.
3. **Tag.** The job pushes `vX.Y.Z` to the release commit. `changeset publish` creates
   `@levdex/openui-geo@X.Y.Z` tags as well; the image and release jobs use `vX.Y.Z`.
4. **Image.** The image job checks out `vX.Y.Z` and builds `server/Dockerfile` natively for amd64 and arm64 at the same time, each on its own runner (no QEMU). The `image-manifest` job then joins the two into the one `X.Y.Z` tag. The per-architecture images carry no SBOM or provenance attestations, because those would stop the merge.
   It pushes `ghcr.io/predicta-markets/geo-server:X.Y.Z` with an SBOM and provenance attached.
5. **GitHub release.** The release job creates a GitHub release for `vX.Y.Z` with the changelog notes.

Every job in `release.yml` runs on GitHub-hosted `ubuntu-latest` runners: npm provenance and npm
trusted publishing need them, and the repository is public, so they are free.

**Rebuilding the image for a published version.** If the image or GitHub release job failed or was
cancelled, run the `release` workflow by hand from `main` (Actions, release, Run workflow) and enter the
version, for example `0.2.0`. The tag `vX.Y.Z` must already exist. This builds and pushes the image and
creates the GitHub release. It never publishes to npm.

A pull request that touches the package, the server, the Dockerfile, `scripts/` or `release.yml` runs
a dry run of the same steps: `pnpm pack` and an amd64 `docker buildx build`, with no push, no cache
writes and no secrets.

### Limit: the "Version packages" PR and CI

The "Version packages" PR is opened with `GITHUB_TOKEN` unless the `RELEASE_PR_TOKEN` secret is
set. With `GITHUB_TOKEN`, the repository setting "Allow GitHub Actions to create and approve pull
requests" (Settings, Actions, General, Workflow permissions) must be on, or the release job fails
with "GitHub Actions is not permitted to create or approve pull requests".

GitHub does not start workflow runs for events made with `GITHUB_TOKEN`, so that PR gets no CI run
of its own. Merging it still publishes straight away, in parallel with main's CI. Options, for a
person to choose:

- Store a GitHub App token or a fine-grained PAT (contents and pull requests: read and write) as the
  `RELEASE_PR_TOKEN` secret. `release.yml` passes it to `changesets/action`, so the PR gets CI runs
  and the repository setting above is not needed.
- Close and reopen the PR before merging. Reopening is a `pull_request` event, which does start CI.

Until one of these is chosen, a person reviews the "Version packages" PR by hand and checks that
`scripts/sync-contract-version.mjs` changed `CONTRACT_VERSION` when the package version changed.

### Tags

| Tag | Made by | Used for |
| --- | --- | --- |
| `@levdex/openui-geo@X.Y.Z` | `changeset publish` | The npm release, as changesets names it. |
| `vX.Y.Z` | `release.yml`, pushed explicitly | The image and GitHub release jobs. |

## Secrets and settings for a person to configure

The agent does not create secrets or ask for them. A person configures these before the first
release:

| Item | Needed for | Notes |
| --- | --- | --- |
| npm trusted publishing (preferred), or `NPM_TOKEN` | Publishing to npm | Trusted publishing: add this repository and `release.yml` as a trusted publisher on npmjs.com. The publish job has `id-token: write`. `NPM_TOKEN` is the fallback: an npm automation token stored as a repository secret. |
| `GITHUB_TOKEN` with `packages: write` | Pushing `ghcr.io/predicta-markets/geo-server` | No secret to add. The image job asks for `packages: write`. Check that the organisation allows the workflow to write packages, and that the GHCR package is linked to this repository. |
| npm provenance | `--provenance` on publish | Needs a **public** repository. On a private repository the first publish fails. |
| "Allow GitHub Actions to create and approve pull requests", or `RELEASE_PR_TOKEN` | Opening the "Version packages" PR | One of the two is required, or every push to `main` fails the release job. The token also gives that PR CI runs. See the limit above. |

## Publishing v0.1.0 (manual)

The first release is a person's step. The card that introduced this process is labelled `manual`.

1. Configure npm trusted publishing or `NPM_TOKEN`, and check that the repository is public.
2. Check that the dry run passed on a recent pull request.
3. Review `release.yml`. It is a protected path.
4. Merge the "Version packages" PR. All pending changesets are minor, so the release is `0.1.0`,
   with contract `0.1`.
5. Check that npm shows `@levdex/openui-geo@0.1.0` with provenance, that
   `ghcr.io/predicta-markets/geo-server:0.1.0` exists, and that the GitHub release `v0.1.0` exists.
6. Start the server from that image and check that `GET /v1/version` reports `contract_version: "0.1"`.

## Related

- [LLM surface](llm-surface.md): the `/v1/version` route and the prompt's contract header.
