---
"@predicta-markets/openui-geo": minor
---

Add the UncertaintyLayer component: shows where a projection is uncertain, so a wide low-to-high range is visible on the map as well as in the table. Areas whose relative width, (high − low) / value, is above a threshold are hatched (`style` `hatch`, the default) or faded in proportion to their width (`style` `fade`). Props: `dataset` (a projection ID), `lowField` and `highField` (default `low` and `high`), `style`, `threshold` (default the 75th percentile of the areas' widths) and `period`, `scenario` and the shared layer props. It follows the map's period and scenario, and draws nothing, with no error, for an observed period that has no range. A "Wide scenario range" key appears in MapLegend while the layer is visible. It is registered with OpenUI and in the contract snapshot. ChangeLayer's labels now stay above every other layer drawn above the basemap labels, so the hatch or fade lightens only the fill and never covers the text.
