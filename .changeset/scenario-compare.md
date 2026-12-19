---
"@predicta-markets/openui-geo": minor
---

Add `ScenarioCompare` (swipe with a draggable divider, or two maps side by side with a shared view) to compare two layer configs on one view, and `ScenarioControl`, a Low / Baseline / High switch for one map. A side is a dataset ID with a scenario or a period (a year or date). Switching is local: it never calls the model and never registers a dataset. Every change is additive.
