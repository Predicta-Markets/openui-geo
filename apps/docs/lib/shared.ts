export const appName = 'Open UI Geo';
export const appDescription =
  'Map components for OpenUI and geo-server, the one server behind them. Documentation for hosts that let their model compose maps.';
export const docsRoute = '/docs';

export const gitConfig = {
  user: 'Predicta-Markets',
  repo: 'openui-geo',
  branch: 'main',
};

// Set at build time from DOCS_BASE_PATH (see next.config.mjs). Empty when served from the root.
export const basePath = process.env.NEXT_PUBLIC_BASE_PATH ?? '';
