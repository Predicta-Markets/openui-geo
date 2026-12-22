---
"@levdex/openui-geo": patch
---

geo-server image: when the container starts as root (for example Railway with `RAILWAY_RUN_UID=0`, whose volumes are root-owned), the entrypoint creates the data folders under `/var/lib/geo-server`, gives them to the `geo` user and drops root before starting anything.
