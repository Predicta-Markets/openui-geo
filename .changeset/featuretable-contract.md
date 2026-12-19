---
"@predicta-markets/openui-geo": minor
---

Add the FeatureTable component: a table of formatted numbers from a dataset or a read-only query, sorted and limited (10 rows by default). Rows link to the map features of the same dataset in the same answer, both ways (hover or focus). Wrap each answer in `GeoAnswer` for the links to work.

A click on a map feature sends the OpenUI action `geo.select`. It is passed to `triggerAction` as `{type: "geo.select", params}` with the human-readable label `Selected <feature_id>`. A host reads `event.type === "geo.select"` and `event.params`, which is `{dataset, feature_id, period?, scenario?}`. `period` and `scenario` are absent until those controls land. The `geo.retry` action is unchanged.
