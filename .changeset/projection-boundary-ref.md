---
"@levdex/openui-geo": patch
---

Read the `geometry_ref` that geo-server stores for a projection joined to a catalogue boundary (`{ boundary, join_key }`). Before, `ChangeLayer` and the other projection components failed with "This projection names no boundary set" on a projection registered with `POST /v1/projections` against a boundary.
