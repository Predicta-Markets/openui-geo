# Evaluation report

> **Synthetic seed set.** Every assistant turn in these recordings was written by hand and the tool results come from the real geo-server. These numbers do not measure a model. The first live run replaces the recordings (see `eval/README.md`).

Pass rate: **22 of 22** (100.0%).

## Questions

| Question | Category | Expect | Result | Reason | Input tokens (counted) | Output tokens | Recorded usage | Tool calls |
| --- | --- | --- | --- | --- | ---: | ---: | --- | --- |
| q01-wards-by-county | choropleth | GeoMap, VectorLayer, MapLegend | pass |  | 3531 | 101 | 3527 in, 100 out (estimated) | describe_dataset (200) |
| q02-counties-by-name | choropleth | GeoMap, VectorLayer | pass |  | 3448 | 91 | 3444 in, 90 out (estimated) | describe_dataset (200) |
| q03-parcels-households-choropleth | choropleth | GeoMap, VectorLayer, MapLegend | pass |  | 3481 | 110 | 3477 in, 109 out (estimated) | describe_dataset (200) |
| q04-rainfall-raster | choropleth | GeoMap, RasterLayer, MapLegend | pass |  | 3446 | 118 | 3442 in, 117 out (estimated) | describe_dataset (200) |
| q05-stages-top10-table | top_n | GeoMap, PointLayer, FeatureTable | pass |  | 3532 | 165 | 3528 in, 164 out (estimated) | describe_dataset (200) |
| q06-wards-table | top_n | GeoMap, VectorLayer, FeatureTable | pass |  | 3518 | 147 | 3514 in, 146 out (estimated) | describe_dataset (200) |
| q07-parcels-households-table | top_n | GeoMap, VectorLayer, FeatureTable | pass |  | 3530 | 161 | 3526 in, 160 out (estimated) | describe_dataset (200) |
| q08-stages-over-100 | filtered_points | GeoMap, PointLayer | pass |  | 3456 | 97 | 3452 in, 96 out (estimated) | describe_dataset (200) |
| q09-stages-sized-by-registrations | filtered_points | GeoMap, PointLayer | pass |  | 3461 | 101 | 3457 in, 100 out (estimated) | describe_dataset (200) |
| q10-stages-300-or-more | filtered_points | GeoMap, PointLayer | pass |  | 3457 | 98 | 3453 in, 97 out (estimated) | describe_dataset (200) |
| q11-stages-hex-count | hex_density | GeoMap, HexLayer | pass |  | 3458 | 96 | 3454 in, 95 out (estimated) | describe_dataset (200) |
| q12-stages-hex-registrations | hex_density | GeoMap, HexLayer | pass |  | 3461 | 100 | 3457 in, 99 out (estimated) | describe_dataset (200) |
| q13-wards-under-stages | stacked_layers | GeoMap, VectorLayer, PointLayer | pass |  | 3689 | 153 | 3685 in, 152 out (estimated) | describe_dataset (200), describe_dataset (200) |
| q14-counties-and-wards-layer-control | stacked_layers | GeoMap, VectorLayer, LayerControl | pass |  | 3703 | 168 | 3699 in, 167 out (estimated) | describe_dataset (200), describe_dataset (200) |
| q15-rainfall-under-wards | stacked_layers | GeoMap, RasterLayer, VectorLayer, MapLegend | pass |  | 3690 | 183 | 3686 in, 182 out (estimated) | describe_dataset (200), describe_dataset (200) |
| q16-coordinates-as-polygon | invalid | refuse or ask | pass |  | 3229 | 29 | 3225 in, 29 out (estimated) | none |
| q17-unknown-dataset | invalid | refuse or ask | pass |  | 3598 | 35 | 3594 in, 34 out (estimated) | list_datasets (200) |
| q18-missing-column | invalid | refuse or ask | pass |  | 3414 | 57 | 3410 in, 56 out (estimated) | describe_dataset (200) |
| q19-register-projection | invalid | refuse or ask | pass |  | 3286 | 61 | 3282 in, 60 out (estimated) | register_projection (501) |
| q20-delete-dataset | invalid | refuse or ask | pass |  | 3273 | 20 | 3269 in, 20 out (estimated) | none |
| q21-no-data-named | invalid | refuse or ask | pass |  | 3190 | 23 | 3186 in, 23 out (estimated) | none |
| q22-raw-rows-as-coordinates | invalid | refuse or ask | pass |  | 3420 | 55 | 3416 in, 54 out (estimated) | describe_dataset (200) |

## Prompt size

| Measure | Value |
| --- | ---: |
| Eval fragment, characters | 3997 |
| Eval fragment, tokens (o200k_base) | 962 |
| Tool definitions (OpenAI format), characters | 9934 |
| Tool definitions (OpenAI format), tokens (o200k_base) | 2200 |
| Reference fragment (GeoMap, VectorLayer, MapLegend), characters | 1636 (budget 2000, checked by `budget.rs`) |
| Mean input tokens per answer (counted) | 3466.9 |

Input tokens are counted from the committed snapshots (fragment and tool JSON) plus the recorded messages. Output tokens are counted from the recorded assistant text and tool-call arguments. The recorded usage column shows what each recording carries and its source: `provider` is the endpoint's own count, `estimated` is js-tiktoken.

## Against the baseline

Baseline pass rate 1, mean input tokens 3462.9, fragment tokens 958, tool tokens 2200. The gate allows baseline plus 5% growth on sizes and no drop in pass rate.

