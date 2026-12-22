#!/bin/sh
# Usage: sh .arya/checks.sh <ts|contract|rust|python|docs>
# Checks only what the branch changed (against origin/main). Each suite exits 0
# with a short message when its part of the repo does not exist yet, so checks pass
# on a nearly empty repository.
#
#   ts        packages/, examples/ and apps/: lint, typecheck, unit tests (pnpm workspace)
#   contract  component Zod schemas: the public contract snapshot must match the code
#   rust      server/: fmt, clippy, tests for the crates that changed
#   python    server/raster/: ruff, mypy, pytest
#   docs      Markdown links to files in the repo resolve
set -eu

suite="${1:-}"
root="$(git rev-parse --show-toplevel)"
cd "$root"

base="$(git merge-base HEAD origin/main 2>/dev/null || git rev-list --max-parents=0 HEAD | tail -1)"
changed() {
  { git diff --name-only --diff-filter=d "$base" -- "$@"; git diff --name-only --diff-filter=d -- "$@"; git ls-files --others --exclude-standard -- "$@"; } | sort -u
}

skip() { echo "checks[$suite]: $1"; exit 0; }

case "$suite" in
  ts)
    [ -f pnpm-workspace.yaml ] || skip "nothing to check yet (no pnpm-workspace.yaml)"
    files="$(changed 'packages/*' 'packages/**/*' 'examples/*' 'examples/**/*' 'apps/*' 'apps/**/*' 'package.json' 'pnpm-lock.yaml' 'tsconfig*.json')"
    [ -n "$files" ] || skip "no TypeScript workspace files changed"
    # Run per package that changed; fall back to every package when root config changed.
    pkgs="$(echo "$files" | sed -n 's#^\(packages/[^/]*\)/.*#\1#p; s#^\(examples/[^/]*\)/.*#\1#p; s#^\(apps/[^/]*\)/.*#\1#p' | sort -u)"
    if echo "$files" | grep -qE '^(package.json|pnpm-lock.yaml|tsconfig[^/]*\.json)$'; then
      pkgs="$(ls -d packages/*/ examples/*/ apps/*/ 2>/dev/null | sed 's#/$##')"
    fi
    for p in $pkgs; do
      [ -f "$p/package.json" ] || continue
      echo "checks[ts]: $p"
      pnpm -C "$p" run --if-present lint
      pnpm -C "$p" run --if-present typecheck
      pnpm -C "$p" run --if-present test --run
    done
    ;;

  contract)
    [ -f packages/openui-geo/package.json ] || skip "nothing to check yet (no packages/openui-geo)"
    files="$(changed 'packages/openui-geo/src/*' 'packages/openui-geo/src/**/*' 'packages/openui-geo/contract/*')"
    [ -n "$files" ] || skip "no component source or contract files changed"
    # schema:check regenerates contract/components.schema.json from the Zod schemas and fails on a diff.
    # A change to the contract needs a changeset (.changeset/*.md) that says major for a breaking change.
    pnpm -C packages/openui-geo run --if-present schema:check
    if [ -n "$(changed 'packages/openui-geo/contract/*')" ] && [ -z "$(changed '.changeset/*.md')" ]; then
      echo "checks[contract]: contract/ changed without a changeset in .changeset/" >&2
      exit 1
    fi
    ;;

  rust)
    [ -f server/Cargo.toml ] || skip "nothing to check yet (no server/Cargo.toml)"
    files="$(changed 'server/*.toml' 'server/Cargo.lock' 'server/crates/*' 'server/crates/**/*' 'server/migrations/*' 'packages/openui-geo/contract/*' 'packages/openui-geo/package.json')"
    [ -n "$files" ] || skip "no Rust files changed"
    cd server
    cargo fmt --all -- --check
    crates="$(echo "$files" | sed -n 's#^server/crates/\([^/]*\)/.*#\1#p' | sort -u)"
    if [ -z "$crates" ] || echo "$files" | grep -qE '^server/(Cargo\.toml|Cargo\.lock|migrations/)'; then
      cargo clippy --workspace --all-targets --locked -- -D warnings
      cargo test --workspace --locked
    else
      for c in $crates; do
        [ -f "crates/$c/Cargo.toml" ] || continue
        name="$(sed -n 's/^name *= *"\(.*\)"/\1/p' "crates/$c/Cargo.toml" | head -1)"
        cargo clippy -p "$name" --all-targets --locked -- -D warnings
        cargo test -p "$name" --locked
      done
    fi
    ;;

  python)
    [ -f server/raster/pyproject.toml ] || skip "nothing to check yet (no server/raster/pyproject.toml)"
    files="$(changed 'server/raster/*' 'server/raster/**/*')"
    [ -n "$files" ] || skip "no raster sidecar files changed"
    cd server/raster
    uv run ruff check .
    uv run ruff format --check .
    uv run mypy src
    uv run pytest -q
    ;;

  docs)
    files="$(changed '*.md' 'docs/*.md' 'docs/**/*.md' 'packages/**/*.md' 'server/**/*.md')"
    [ -n "$files" ] || skip "no Markdown changed"
    status=0
    for f in $files; do
      dir="$(dirname "$f")"
      # Relative links only: [text](path) where path has no scheme and no leading #.
      for link in $(grep -oE '\]\([^)#: ]+(#[^)]*)?\)' "$f" | sed -E 's/^\]\(([^)#]+).*/\1/' | sort -u); do
        if [ ! -e "$dir/$link" ] && [ ! -e "$link" ]; then
          echo "checks[docs]: $f links to missing $link" >&2
          status=1
        fi
      done
    done
    exit $status
    ;;

  *)
    echo "usage: sh .arya/checks.sh <ts|contract|rust|python|docs>" >&2
    exit 2
    ;;
esac
