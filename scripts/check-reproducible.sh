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
  for f in stages_sample.arrow stages_sample_where_registrations_gt_100.arrow; do
    uv run --no-project --with pyarrow python -I -c "import sys,pyarrow.ipc as ipc; bs=list(ipc.open_stream(sys.argv[1])); print(len(bs)); print([b.to_pylist() for b in bs])" "$d/$f"
  done
  gdalinfo -checksum "$d/rainfall_sample.tif" | grep -E 'Checksum|Size is'
  ogrinfo -al -so "$d/wards_sample.pmtiles" | grep -E 'Feature Count|Extent'
}
dump "$A" > "$A/dump.txt"; dump "$B" > "$B/dump.txt"
cmp "$A/dump.txt" "$B/dump.txt" && echo "check-reproducible: ok"
