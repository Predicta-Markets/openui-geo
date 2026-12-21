#!/bin/sh
# Local release step 1: apply the pending changesets, then commit and tag the bump.
# Nothing is pushed. Run `pnpm release:publish` next, then `git push --follow-tags`.
set -eu
cd "$(dirname "$0")/.."
if [ -n "$(git status --porcelain)" ]; then
  echo "Working tree is not clean; commit or stash first." >&2
  exit 1
fi
pnpm exec changeset version
# Present once the OUG-38 release automation lands: keeps the contract version in step.
if [ -f scripts/sync-contract-version.mjs ]; then
  node scripts/sync-contract-version.mjs
fi
pnpm install --lockfile-only
version="$(node -p "require('./packages/openui-geo/package.json').version")"
git add -A
git commit -m "chore: version packages v$version"
git tag "v$version"
echo "Committed and tagged v$version (not pushed)."
