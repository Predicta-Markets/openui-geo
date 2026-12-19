// The colormaps a RasterLayer may ask for, and a short stop list per name for the legend's
// gradient. The server (geo-server's raster.rs, PUBLIC_COLORMAPS) owns the list; a test in src/openui
// reads it and fails if the two drift. The stops approximate TiTiler's tables: the legend is a
// guide, and the exact colours come from the tiles. A follow-up can serve the colormap from the
// server if exact colours matter.

/** The allow-listed colormap names, in the order the server lists them. */
export const RASTER_COLORMAPS = ["blues", "viridis", "rdbu", "openui"] as const;
export type RasterColormap = (typeof RASTER_COLORMAPS)[number];

/**
 * Evenly spaced colour stops from the low end to the high end, per colormap. `openui` is the
 * server's three-stop placeholder palette (raster.rs / app.py), so its stops are exact.
 */
const STOPS: Readonly<Record<RasterColormap, readonly string[]>> = {
  blues: ["#f7fbff", "#deebf7", "#c6dbef", "#9ecae1", "#6baed6", "#4292c6", "#2171b5", "#08519c", "#08306b"],
  viridis: ["#440154", "#482878", "#3e4989", "#31688e", "#26828e", "#1f9e89", "#35b779", "#6ece58", "#b5de2b", "#fde725"],
  rdbu: ["#67001f", "#b2182b", "#d6604d", "#f4a582", "#fddbc7", "#f7f7f7", "#d1e5f0", "#92c5de", "#4393c3", "#2166ac", "#053061"],
  openui: ["#eef4fb", "#5c96cc", "#1f4e79"],
};

/** The colour stops for a colormap, low end first. */
export function colormapStops(name: RasterColormap): readonly string[] {
  return STOPS[name];
}

/** A CSS `linear-gradient` for the legend bar, low end on the left. */
export function colormapGradient(name: RasterColormap): string {
  return `linear-gradient(to right, ${STOPS[name].join(", ")})`;
}

export function isRasterColormap(value: string): value is RasterColormap {
  return (RASTER_COLORMAPS as readonly string[]).includes(value);
}
