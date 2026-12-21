"""Write the 2030 range fixture for UncertaintyLayer tests as an Arrow IPC stream.

Reads projection_sample.parquet and writes the `baseline` rows of period 2030, 12 rows, in the shape
of the range query's `/v1/query` Arrow response (projection-adapter.ts projectionRangeSql): `feature_id`,
`value`, `low`, `high`, `has_low`, `has_high` and `is_projected`. has_low and has_high are the
`IS NOT NULL` flags the query adds; here every bound is set, so both are true.

The sample's own range is the same width everywhere (2 x 0.30), so it cannot show a wide and a
narrow split. This script rewrites only `low` and `high`, by a fixed rule (not by a random
generator):

    low  = value * (1 - spread / 2)
    high = value * (1 + spread / 2)

The relative width (high - low) / value is then exactly `spread`. Three wards are wide (0.30) and
nine are narrow (0.02). The wide ward codes are the constant WIDE below. projection_sample.parquet
is not changed, so the server tests keep their values.

Synthetic data, CC0. Standard library output is not possible (Arrow needs pyarrow), so run it with:
  uv run --no-project --with pyarrow python -I scripts/make_range_fixture.py IN_PARQUET OUT_ARROW
It writes only OUT_ARROW. It is not part of make-fixtures.sh.
"""
import sys

import pyarrow as pa
import pyarrow.ipc as ipc
import pyarrow.parquet as pq

PERIOD = "2030"
SCENARIO = "baseline"
WIDE_SPREAD = 0.30
NARROW_SPREAD = 0.02
# Ward codes from make_geoparquet.py (KE047001 to KE047012). Three wards are wide.
WIDE = frozenset({"KE047002", "KE047007", "KE047011"})


def main(src: str, dst: str) -> None:
    rows = [
        r
        for r in pq.read_table(src).to_pylist()
        if r["scenario"] == SCENARIO and r["period"] == PERIOD
    ]
    rows.sort(key=lambda r: r["feature_id"])
    if len(rows) != 12:
        raise SystemExit(f"expected 12 baseline {PERIOD} rows, found {len(rows)}")

    out = {"feature_id": [], "value": [], "low": [], "high": [], "has_low": [], "has_high": [], "is_projected": []}
    for r in rows:
        spread = WIDE_SPREAD if r["feature_id"] in WIDE else NARROW_SPREAD
        v = float(r["value"])
        out["feature_id"].append(r["feature_id"])
        out["value"].append(v)
        out["low"].append(round(v * (1 - spread / 2), 2))
        out["high"].append(round(v * (1 + spread / 2), 2))
        out["has_low"].append(True)
        out["has_high"].append(True)
        out["is_projected"].append(bool(r["is_projected"]))

    table = pa.table({
        "feature_id": pa.array(out["feature_id"], pa.string()),
        "value": pa.array(out["value"], pa.float64()),
        "low": pa.array(out["low"], pa.float64()),
        "high": pa.array(out["high"], pa.float64()),
        "has_low": pa.array(out["has_low"], pa.bool_()),
        "has_high": pa.array(out["has_high"], pa.bool_()),
        "is_projected": pa.array(out["is_projected"], pa.bool_()),
    })
    with pa.OSFile(dst, "wb") as sink:
        with ipc.new_stream(sink, table.schema) as writer:
            writer.write_table(table)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("usage: make_range_fixture.py IN_PARQUET OUT_ARROW")
    main(sys.argv[1], sys.argv[2])
