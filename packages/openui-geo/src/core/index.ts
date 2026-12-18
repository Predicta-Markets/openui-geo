// Map core: components, layers, controls and the geo-server client. No OpenUI imports.
export * from "./api-types";
export { GeoError } from "./errors";
export { getGeoPrompt, getGeoTools, type LlmOptions, type ToolFormat, type OpenAiTool, type AnthropicTool, type McpTool } from "./llm";
export { createGeoClient, type GeoClient, type GeoClientOptions } from "./client";
export { GeoProvider, useGeoClient, type GeoProviderProps } from "./provider";
export {
  useDataset,
  useLayerData,
  useProjectionAreas,
  useProjectionPeriods,
  useQuery,
  usePointQuery,
  useTileJson,
  type AsyncState,
  type Status,
} from "./hooks";
export { PointLayer, type PointLayerProps } from "./PointLayer";
export { ChangeLayer, type ChangeLayerProps } from "./ChangeLayer";
export { ProjectedTag } from "./ProjectedTag";
export { isProjectedFor, latestPeriod, type LayerProjectedMeta, type PeriodFlag } from "./projected";
export { SizeLegend, type SizeLegendProps } from "./SizeLegend";
export { LayerErrorCard, type RetryInfo } from "./LayerErrorCard";
export { MapLoading } from "./MapLoading";
export { GeoMap, type GeoMapProps } from "./GeoMap";
export { VectorLayer, type VectorLayerProps, type VectorLayerMeta } from "./VectorLayer";
export { RasterLayer, type RasterLayerProps, type RasterLayerMeta, type LayerMeta } from "./RasterLayer";
export { MapLegend, type MapLegendProps } from "./MapLegend";
export { LayerControl, layerName, type LayerControlProps } from "./LayerControl";
export type { ScaleKind, Scale } from "./scale";
export { BASEMAP_NAMES, BASEMAP_STYLES, resolveBasemap, type BasemapName } from "./basemaps";
export { computeStack, type LayerKind, type StackEntry, type StackItem } from "./layer-stack";
export {
  LayerRegistry,
  useGeoMap,
  useGeoMapLayers,
  useLayerMeta,
  useLayerStatuses,
  useMapPeriod,
  useSetMapPeriod,
  useRegisterLayer,
  useReportLayerStatus,
  type LayerStatus,
  type LayerRegistration,
} from "./layer-registry";
export {
  GeographyMatchReview,
  resolutionOf,
  acceptAllEligible,
  GREEN_AT,
  type GeographyMatchReviewProps,
  type MatchResolution,
} from "./GeographyMatchReview";
