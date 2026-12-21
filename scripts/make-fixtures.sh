#!/bin/sh
# Regenerates the fixtures in testdata/ (synthetic, fixed seed, CC0). Needs GDAL (ogr2ogr with the
# PMTiles driver, gdal_translate) and uv. GeoParquet is written with pyarrow and shapely, which are
# declared on the command line only, so nothing is added to the workspace or its lockfile.
# "Reproduce" means equivalent content, not identical bytes.
# Usage: scripts/make-fixtures.sh [OUT_DIR]   (default testdata)
set -eu
OUT=${1:-testdata}
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$OUT"

ogrinfo --formats | grep -q 'PMTiles' || { echo "make-fixtures: GDAL has no PMTiles driver" >&2; exit 1; }

uv run --no-project --with pyarrow --with shapely python -I scripts/make_geoparquet.py "$OUT" "$WORK"
uv run --no-project --with pyarrow python -I scripts/make_arrow_points.py "$OUT"
uv run --no-project --with pyarrow python -I scripts/make_values_fixture.py "$OUT"

rm -f "$OUT/wards_sample.pmtiles" "$OUT/rainfall_sample.tif"
ogr2ogr -f PMTiles "$OUT/wards_sample.pmtiles" "$WORK/wards.geojson" -nln wards -dsco MINZOOM=8 -dsco MAXZOOM=12
gdal_translate -q -of COG -a_srs EPSG:4326 -co COMPRESS=DEFLATE "$WORK/rainfall.asc" "$OUT/rainfall_sample.tif"

# Upload fixtures for registration tests (stdlib Python plus GDAL; no network).
python3 -I scripts/make_ingest_fixtures.py "$OUT" "$WORK"
gdal_translate -q -of GTiff -a_srs EPSG:4326 "$WORK/plain.asc" "$OUT/rainfall_plain.tif"

sh scripts/check-fixtures.sh "$OUT"
