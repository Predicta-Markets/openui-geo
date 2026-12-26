## What changed and why

<!-- Link the issue this closes, for example "Closes #123". For anything bigger than a small fix, open an issue first. -->

## How you checked it

<!-- The checks you ran, or the steps to see the change working. Tests never call a model or the network. -->

## Checklist

- [ ] The change has tests. A bug fix starts with a test that fails.
- [ ] I ran `sh .arya/checks.sh` for the part I changed (`ts`, `contract`, `rust`, `python` or `docs`).
- [ ] Commits are [conventional commits](https://www.conventionalcommits.org/) with a scope, for example `fix(legend): gap between ramp labels`.
- [ ] I added a changeset (`pnpm changeset`) if the change affects the published package or `contract/`. A breaking schema change is `major`.
- [ ] A new page in `docs/` is listed in `apps/docs/scripts/sync-content.mjs`.
- [ ] Database changes are new sqlx migrations, not edits to old ones.
- [ ] New dependencies are MIT, BSD, Apache-2.0 or ISC licensed, and no GADM data is added.
- [ ] UI changes match [docs/design/mockups](../docs/design/mockups). Copy is sentence case, with no emoji, and projected values look different from observed ones.

See [CONTRIBUTING.md](../CONTRIBUTING.md) for the details.
