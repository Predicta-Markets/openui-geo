---
"@predicta-markets/openui-geo": minor
---

Add the ChangeLayer component: a projection joined to its boundary set, each area coloured by its change between a baseline period and the period shown, on a diverging blue–orange ramp centred on 0, with signed labels (for example "Ward 2 +41%"). Props: `dataset` (a projection ID), `baselinePeriod`, `period` (else the map's period, else the latest), `scenario` (default `baseline`), `measure` (`absolute` or `percent`) and the shared layer props. It is registered with OpenUI and in the contract snapshot.

Projected values now look different from observed ones everywhere: a dashed outline, a "Projected" tag (on the map, top centre, and in the legend), and "projected" in tooltips and aria text. The mark follows `is_projected` for the period shown, so an observed period shows none. VectorLayer decides this per period rather than from the dataset kind; the kind is only the fallback while the periods are unknown. The VectorLayer and MapLegend props are unchanged; the legend's `Projected values` key is drawn from the same rule.
