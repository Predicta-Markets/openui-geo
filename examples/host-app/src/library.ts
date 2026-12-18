import { geoLibrary } from "@predicta-markets/openui-geo/openui";
import type { Library } from "@openuidev/react-lang";

// One library per root component. The host's own components would go in `components` here.
const cache = new Map<string, Library>();

export function libraryFor(root: string): Library {
  let lib = cache.get(root);
  if (!lib) {
    lib = geoLibrary({ root });
    cache.set(root, lib);
  }
  return lib;
}
