---
"@predicta-markets/openui-geo": minor
---

Add the VectorLayer component (colours a vector dataset by a numeric or categorical column, with sequential, diverging or categorical scales) and the MapLegend component (a legend for one VectorLayer). Both are registered with OpenUI and in the contract snapshot. The scale colours come from one palette, checked for legibility and deuteranopia.

VectorLayer also takes `categories` (1 to 4 unique values, all text or all whole numbers), which the ticket's prop list does not name: a categorical scale needs its category values to colour and label them.
