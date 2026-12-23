---
"@levdex/openui-geo": patch
---

Fix a layer failing with "Style is not done loading" when its data arrives before the basemap style has loaded. This showed up on fast connections with a `RasterLayer`. `GeoMap` now waits for the first style and draws the layer after it.
