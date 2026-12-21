// OpenUI registration: defineComponent, Zod schemas and the geoComponents export.
import { createLibrary, type DefinedComponent, type Library } from "@openuidev/react-lang";
// Layer and control modules register themselves with `registerGeoChild` when imported, before
// GeoMap is defined, so the GeoMap `children` union includes them. Keep these imports above GeoMap.
import { defineFeatureTable } from "./FeatureTable";
import { MapLegend } from "./MapLegend";
import { LayerControl } from "./LayerControl";
import { TimeSlider } from "./TimeSlider";
import { ScenarioCompare } from "./ScenarioCompare";
import { ScenarioControl } from "./ScenarioControl";
import { GeographyMatchReview } from "./GeographyMatchReview";
import { VectorLayer } from "./VectorLayer";
import { RasterLayer } from "./RasterLayer";
import { defineGeoMap } from "./GeoMap";
import { PointLayerDefinition } from "./PointLayer";
import { HexLayerDefinition } from "./HexLayer";
import { ChangeLayerDefinition } from "./ChangeLayer";
import { UncertaintyLayerDefinition } from "./UncertaintyLayer";
import { registerGeoChild } from "./children";

export { registerGeoChild, type GeoChildKind } from "./children";
export { MAX_LAYERS } from "./children";
export { useGeoSelectAction } from "./actions";

registerGeoChild(PointLayerDefinition, "layer");
registerGeoChild(HexLayerDefinition, "layer");

/** Every geo component, ready to merge into a host's OpenUI library. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export const geoComponents: DefinedComponent<any>[] = [
  defineGeoMap(),
  VectorLayer,
  RasterLayer,
  PointLayerDefinition,
  HexLayerDefinition,
  ChangeLayerDefinition,
  UncertaintyLayerDefinition,
  MapLegend,
  LayerControl,
  TimeSlider,
  ScenarioControl,
  ScenarioCompare,
  defineFeatureTable(),
  GeographyMatchReview,
];

export interface GeoLibraryOptions {
  /** The host's own components, merged with the geo ones. */
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  components?: DefinedComponent<any>[];
  /** Root component name. Defaults to "GeoMap". */
  root?: string;
}

/** Build a library of the host's components plus the geo ones. */
export function geoLibrary(options: GeoLibraryOptions = {}): Library {
  return createLibrary({
    components: [...(options.components ?? []), ...geoComponents],
    root: options.root ?? "GeoMap",
  });
}
