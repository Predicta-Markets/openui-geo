// Map core: components, layers, controls and the geo-server client. No OpenUI imports.
export * from "./api-types";
export { GeoError, readableError, QUERY_ERROR_MESSAGES } from "./errors";
export { getGeoPrompt, getGeoTools, type LlmOptions, type ToolFormat, type OpenAiTool, type AnthropicTool, type McpTool } from "./llm";
export { createGeoClient, type GeoClient, type GeoClientOptions } from "./client";
export { GeoProvider, useGeoClient, useContractMismatch, type GeoProviderProps, type ContractMismatch } from "./provider";
export { ContractVersionNotice } from "./ContractVersionNotice";
export { CONTRACT_VERSION, checkContractVersion, type ContractVersionCheck } from "./version";
export {
  useDataset,
  useLayerData,
  useProjectionAreas,
  useProjectionPeriods,
  useProjectionRanges,
  usePeriods,
  useQuery,
  useRows,
  usePointQuery,
  useTileJson,
  type AsyncState,
  type RowsSource,
  type Status,
} from "./hooks";
export { GeoAnswer, useFeatureInteraction, type GeoSelectParams, type SelectExtra } from "./interaction";
export { datasetRowsSql, DATASET_ID, quoteIdent, type DatasetRowsInput } from "./sql";
export { FeatureTable, type FeatureTableProps, type FeatureTableColumn, type FeatureFormat } from "./FeatureTable";
export { PointLayer, type PointLayerProps } from "./PointLayer";
export { HexLayer, type HexLayerProps } from "./HexLayer";
export { ChangeLayer, type ChangeLayerProps } from "./ChangeLayer";
export { UncertaintyLayer, type UncertaintyLayerProps } from "./UncertaintyLayer";
export { isUncertaintyMeta, type UncertaintyMeta, type UncertaintyStyle } from "./uncertainty";
export { ProjectedTag } from "./ProjectedTag";
export { isProjectedFor, latestPeriod, periodYear, type LayerProjectedMeta, type PeriodFlag } from "./projected";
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
export { TimeSlider, type TimeSliderProps } from "./TimeSlider";
export { parsePeriods, stepPeriods, type PeriodSet, type PeriodOption, type PeriodStep, type PeriodKind } from "./periods";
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
  usePeriod,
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
