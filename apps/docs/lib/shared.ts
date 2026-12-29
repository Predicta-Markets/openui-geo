export const appName = 'Open UI Geo';
export const appDescription =
  'Open source map components for OpenUI and React, with one server behind them. Your model picks a dataset and answers with a map.';
/** The site's address, for the sitemap and for each page's canonical link. */
export const siteUrl = 'https://openuigeo.levdex.io';
export const docsRoute = '/docs';

export const gitConfig = {
  user: 'Predicta-Markets',
  repo: 'openui-geo',
  branch: 'main',
};

// Set at build time from DOCS_BASE_PATH (see next.config.mjs). Empty when served from the root.
export const basePath = process.env.NEXT_PUBLIC_BASE_PATH ?? '';
