---
"@levdex/openui-geo": patch
---

Fix the prompt fragment listing component props alphabetically. OpenUI Lang arguments are positional, so a model that followed the signature `GeoMap(basemap?, center?, children?, zoom?)` wrote the centre into the basemap and got "basemap: Invalid option". The contract now records each component's props in positional order (`args`), and the fragment lists them that way: `GeoMap(center?, zoom?, basemap?, children?)`.
