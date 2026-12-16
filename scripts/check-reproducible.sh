#!/bin/sh
# Generates the fixtures twice and compares content (not bytes).
set -eu
A=$(mktemp -d); B=$(mktemp -d)
trap 'rm -rf "$A" "$B"' EXIT
sh scripts/make-fixtures.sh "$A" >/dev/null
sh scripts/make-fixtures.sh "$B" >/dev/null
dump() {
  d=$1
  for f in nairobi_wards_sample.geoparquet stages_sample.geoparquet projection_sample.parquet; do
    uv run --no-project --with pyarrow python -I -c "import sys,pyarrow.parquet as pq; print(pq.read_table(sys.argv[1]).to_pylist())" "$d/$f"
  done
  gdalinfo -checksum "$d/rainfall_sample.tif" | grep -E 'Checksum|Size is'
  ogrinfo -al -so "$d/wards_sample.pmtiles" | grep -E 'Feature Count|Extent'
}
dump "$A" > "$A/dump.txt"; dump "$B" > "$B/dump.txt"
cmp "$A/dump.txt" "$B/dump.txt" && echo "check-reproducible: ok"
