# Test data

Small fixtures for tests: GeoParquet, PMTiles, COG, a sample boundary set and projection files.

Rules:

- Small files only. Keep each fixture to a few hundred kilobytes at most.
- Record the source and licence of every fixture in this file when you add it.
- Licences: MIT, BSD, Apache-2.0, ISC, CC0 or CC-BY (with credit). Never add GADM data.
- Tests never call the network or a model; they read these files.
