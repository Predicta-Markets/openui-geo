#!/bin/sh
# Asserts the fixtures in DIR (default testdata) have the shape tests rely on.
set -eu
DIR=${1:-testdata}
fail() { echo "check-fixtures: $*" >&2; exit 1; }

for f in nairobi_wards_sample.geoparquet nairobi_counties_sample.geoparquet stages_sample.geoparquet stages_sample.arrow stages_sample_where_registrations_gt_100.arrow wards_sample.pmtiles rainfall_sample.tif projection_sample.parquet; do
  [ -f "$DIR/$f" ] || fail "missing $f"
  [ "$(wc -c < "$DIR/$f")" -lt 2097152 ] || fail "$f is 2 MB or more"
done

for f in parcels_utm37s.zip parcels_sample.geojson parcels_sample.gpkg clinics_latlon.csv parcels_wkt.csv rainfall_plain.tif; do
  [ -f "$DIR/$f" ] || fail "missing $f"
done
gdalinfo "$DIR/rainfall_sample.tif" | grep -q 'LAYOUT=COG' || fail "rainfall_sample.tif is not a COG"
ogrinfo "$DIR/wards_sample.pmtiles" | grep -q '^1: ' || fail "wards_sample.pmtiles has no layer"

uv run --no-project --with pyarrow python -I - "$DIR" <<'PY'
import sys
import pyarrow.parquet as pq
d = sys.argv[1]
def fail(m): sys.exit("check-fixtures: " + m)

w = pq.read_table(f"{d}/nairobi_wards_sample.geoparquet")
if w.num_rows != 12: fail("wards: expected 12 rows")
for c in ("pcode", "ward_name", "parent_pcode", "geometry"):
    if c not in w.column_names: fail("wards: missing " + c)
if b"geo" not in (w.schema.metadata or {}): fail("wards: no geo metadata")

c = pq.read_table(f"{d}/nairobi_counties_sample.geoparquet")
if c.num_rows != 2: fail("counties: expected 2 rows")
for col in ("pcode", "county_name", "geometry"):
    if col not in c.column_names: fail("counties: missing " + col)
if {r["pcode"] for r in c.to_pylist()} != {r["parent_pcode"] for r in w.to_pylist()}:
    fail("counties: pcodes must equal the wards' parent_pcode values")

s = pq.read_table(f"{d}/stages_sample.geoparquet")
if not 480 <= s.num_rows <= 520: fail("stages: expected about 500 rows")
if "registrations" not in s.column_names: fail("stages: missing registrations")

p = pq.read_table(f"{d}/projection_sample.parquet").to_pylist()
ids = {r["pcode"] for r in w.to_pylist()}
if {r["feature_id"] for r in p} != ids: fail("projection: feature ids differ from wards")
for fid in ids:
    for sc in ("baseline", "low", "high"):
        got = {r["period"]: r["is_projected"] for r in p if r["feature_id"] == fid and r["scenario"] == sc}
        want = {str(y): y >= 2025 for y in range(2019, 2031)}
        if got != want: fail(f"projection: {fid}/{sc} periods or is_projected wrong")
import pyarrow.ipc as ipc
a = ipc.open_stream(f"{d}/stages_sample.arrow")
a_batches = list(a)
if sum(b.num_rows for b in a_batches) != 500: fail("stages_sample.arrow: expected 500 rows")
if len(a_batches) < 2: fail("stages_sample.arrow: expected several record batches")
if a.schema.field("geometry").metadata.get(b"ARROW:extension:name") != b"geoarrow.wkb":
    fail("stages_sample.arrow: geometry lacks geoarrow.wkb metadata")
w = ipc.open_stream(f"{d}/stages_sample_where_registrations_gt_100.arrow")
w_batches = list(w)
want = sum(1 for r in s.column("registrations").to_pylist() if r > 100)
got = sum(b.num_rows for b in w_batches)
if got != want: fail(f"where fixture: {got} rows, expected {want} (registrations > 100)")
if len(w_batches) < 2: fail("where fixture: expected several record batches")
print("check-fixtures: ok")
PY
