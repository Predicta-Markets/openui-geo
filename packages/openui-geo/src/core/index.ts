// Map core: components, layers, controls and the geo-server client. No OpenUI imports.
export * from "./api-types";
export { GeoError } from "./errors";
export { getGeoPrompt, getGeoTools, type LlmOptions, type ToolFormat, type OpenAiTool, type AnthropicTool, type McpTool } from "./llm";
export { createGeoClient, type GeoClient, type GeoClientOptions } from "./client";
export { GeoProvider, useGeoClient, type GeoProviderProps } from "./provider";
export { useDataset, useLayerData, useQuery, usePointQuery, useTileJson, type AsyncState, type Status } from "./hooks";
export { PointLayer, type PointLayerProps } from "./PointLayer";
export { SizeLegend, type SizeLegendProps } from "./SizeLegend";
export { LayerErrorCard, type RetryInfo } from "./LayerErrorCard";
export { MapLoading } from "./MapLoading";
export { GeoMap, type GeoMapProps, type MapView, DEFAULT_CENTER, DEFAULT_ZOOM } from "./GeoMap";
export { VectorLayer, type VectorLayerProps, type VectorLayerMeta } from "./VectorLayer";
export { RasterLayer, type RasterLayerProps, type RasterLayerMeta, type LayerMeta } from "./RasterLayer";
export { ScenarioCompare, type ScenarioCompareProps, type CompareSide, type CompareMode } from "./ScenarioCompare";
export { ScenarioControl, DEFAULT_SCENARIO, type ScenarioControlProps } from "./ScenarioControl";
export { scenarioFilter, type ScenarioSelection, type ScenarioFilter } from "./scenario-source";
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
  useScenario,
  useLayerStatuses,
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
