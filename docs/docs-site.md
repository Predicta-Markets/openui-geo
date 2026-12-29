# Documentation site

The documentation site is built with [Fumadocs](https://fumadocs.dev) (Next.js, static export) and deployed to GitHub Pages. It
publishes the Markdown in this `docs/` folder and the root `README.md`, so there is one source: edit the Markdown, not the site.

## Run it locally

```sh
pnpm install
pnpm -C apps/docs dev
```

The site is at <http://localhost:3000>. `pnpm -C apps/docs run sync` copies and adapts the Markdown into
`apps/docs/content/docs/` first (`dev` and `build:site` do this for you). That folder is generated and git-ignored.
To build exactly what Pages serves (the custom domain serves the site at the root, so no base path):

```sh
pnpm -C apps/docs run build:site
```

The static files are in `apps/docs/out/`.

## Add or move a page

1. Add the Markdown file to `docs/`. Start it with a `# Title` line: the site turns it into the page title.
2. Add its name to the `nav` list in `apps/docs/scripts/sync-content.mjs` (or to `repoOnly`, for docs about working on this
   repository, which are not published). The script fails on a file that is in neither, so a new doc is a deliberate choice.
3. Add one sentence about it to `descriptions` in the same script, for search results. The script fails without it. The page is
   then in `/sitemap.xml` by itself.
4. Link to other pages with relative `.md` paths, as the other docs do. The script turns them into site links, and links to
   other files in the repository (for example `../server/README.md`) into links to the file on GitHub.

## Deployment

`.github/workflows/docs-site.yml` builds the site on every pull request that touches the docs, and deploys it on a push to
`main`. The site is served at https://openuigeo.levdex.io/ (Settings > Pages > Custom domain), so it has no base path.
If the custom domain is ever removed, the site moves to `https://<owner>.github.io/<repo>/`: set `DOCS_BASE_PATH` in the
workflow to `/<repository name>` (for example `/openui-geo`), or every asset and link breaks.

The custom domain needs a DNS `CNAME` record, `openuigeo` pointing at `predicta-markets.github.io`. Once GitHub's DNS check
passes, turn on Enforce HTTPS.

One-time setup, by a repository admin: Settings > Pages > Build and deployment > Source > **GitHub Actions**.
