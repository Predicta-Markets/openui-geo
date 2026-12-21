// The spatial-join output on a map (OUG-43, criterion 3): the program that colours the sample wards by
// the stages counted in each one. `POST /v1/geographies/spatial-join` returns a table dataset keyed to the
// ward boundary; `JOIN_DATASET_ID` stands for its `ds_` ID. A person opens the eval page with this
// program in the URL, after putting the real ID in:
//   /eval/?lang=<encodeURIComponent(JOIN_OUTPUT_PROGRAM)>
// packages/openui-geo/test/openui/joined-vectorlayer-render.test.tsx renders this same text.

export const JOIN_DATASET_ID = "ds_stages_by_ward";

/** The class breaks: the sample counts (31 to 60) in three bands, outer ends included. */
export const JOIN_BREAKS = [30, 37, 42, 61];

export const JOIN_OUTPUT_PROGRAM = [
  `joined = VectorLayer("joined", "${JOIN_DATASET_ID}", "point_count", "sequential", [${JOIN_BREAKS.join(", ")}])`,
  `legend = MapLegend("Stages by ward", "joined")`,
  `root = GeoMap([36.9, -1.3], 9, "light", [joined, legend])`,
].join("\n");
