// Map core: components, layers, controls and the geo-server client. No OpenUI imports.
export * from "./api-types";
export { GeoError } from "./errors";
export { createGeoClient, type GeoClient, type GeoClientOptions } from "./client";
export { GeoProvider, useGeoClient, type GeoProviderProps } from "./provider";
export { useDataset, useLayerData, useQuery, usePointQuery, type AsyncState, type Status } from "./hooks";
export { PointLayer, type PointLayerProps } from "./PointLayer";
export { SizeLegend, type SizeLegendProps } from "./SizeLegend";
export { LayerErrorCard, type RetryInfo } from "./LayerErrorCard";
export { MapLoading } from "./MapLoading";
export { GeoMap, type GeoMapProps } from "./GeoMap";
export { BASEMAP_NAMES, BASEMAP_STYLES, resolveBasemap, type BasemapName } from "./basemaps";
export { computeStack, type LayerKind, type StackEntry, type StackItem } from "./layer-stack";
export {
  LayerRegistry,
  useGeoMap,
  useGeoMapLayers,
  useLayerStatuses,
  useRegisterLayer,
  useReportLayerStatus,
  type LayerStatus,
  type LayerRegistration,
} from "./layer-registry";
