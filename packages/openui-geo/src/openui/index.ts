// OpenUI registration: defineComponent, Zod schemas and the geoComponents export.
import { createLibrary, type DefinedComponent, type Library } from "@openuidev/react-lang";
// Layer and control modules register themselves with `registerGeoChild` here, before GeoMap
// is defined, so the GeoMap `children` union includes them.
import { defineFeatureTable } from "./FeatureTable";
import { defineGeoMap } from "./GeoMap";

export { registerGeoChild, type GeoChildKind } from "./children";
export { MAX_LAYERS } from "./children";
export { useGeoSelectAction } from "./actions";

/** Every geo component, ready to merge into a host's OpenUI library. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export const geoComponents: DefinedComponent<any>[] = [defineGeoMap(), defineFeatureTable()];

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
