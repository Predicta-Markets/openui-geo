// Named free basemap styles. Keep every URL here so a change of provider is one edit.
// All are keyless vector styles. OpenFreeMap (https://openfreemap.org) is free with attribution;
// the Carto styles are free for the same use but have their own terms: check them before shipping
// a commercial host.
export const BASEMAP_NAMES = ["light", "dark", "streets", "minimal"] as const;
export type BasemapName = (typeof BASEMAP_NAMES)[number];

export const BASEMAP_STYLES: Record<BasemapName, string> = {
  light: "https://tiles.openfreemap.org/styles/positron",
  dark: "https://basemaps.cartocdn.com/gl/dark-matter-gl-style/style.json",
  streets: "https://tiles.openfreemap.org/styles/liberty",
  minimal: "https://basemaps.cartocdn.com/gl/positron-nolabels-gl-style/style.json",
};

export function isBasemapName(value: string): value is BasemapName {
  return (BASEMAP_NAMES as readonly string[]).includes(value);
}

/** A named style maps to its URL; any other string is treated as a style URL (hosts only). */
export function resolveBasemap(basemap: string): string {
  return isBasemapName(basemap) ? BASEMAP_STYLES[basemap] : basemap;
}
