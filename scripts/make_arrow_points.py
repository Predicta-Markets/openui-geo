"""Write the point fixtures as Arrow IPC streams, the shape geo-server's /v1/query returns.

Reads stages_sample.geoparquet and writes:
- stages_sample.arrow: all rows (the `dataset` path).
- stages_sample_where_registrations_gt_100.arrow: `SELECT * FROM ds_stages_sample
  WHERE registrations > 100` (the `query` path).

The geometry column is WKB with field metadata ARROW:extension:name=geoarrow.wkb. Each stream is
written in batches of 64 rows, so every file has several record batches. Synthetic data, CC0.

Usage: make_arrow_points.py OUT_DIR   (OUT_DIR holds stages_sample.geoparquet)
"""
import sys
from pathlib import Path

import pyarrow as pa
import pyarrow.compute as pc
import pyarrow.parquet as pq

out = Path(sys.argv[1])
BATCH_ROWS = 64
GEOARROW_META = {"ARROW:extension:name": "geoarrow.wkb"}


def as_arrow_points(table):
    """Reorder the columns and mark geometry as geoarrow.wkb binary."""
    schema = pa.schema([
        pa.field("stage_id", pa.string()),
        pa.field("registrations", pa.int64()),
        pa.field("geometry", pa.binary(), metadata=GEOARROW_META),
    ])
    return pa.Table.from_arrays(
        [
            table["stage_id"].cast(pa.string()),
            table["registrations"].cast(pa.int64()),
            table["geometry"].cast(pa.binary()),
        ],
        schema=schema,
    )


def write_stream(path, table):
    with pa.OSFile(str(path), "wb") as sink:
        with pa.ipc.new_stream(sink, table.schema) as writer:
            for batch in table.to_batches(max_chunksize=BATCH_ROWS):
                writer.write_batch(batch)


stages = as_arrow_points(pq.read_table(out / "stages_sample.geoparquet"))
write_stream(out / "stages_sample.arrow", stages)

subset = stages.filter(pc.greater(stages["registrations"], 100))
write_stream(out / "stages_sample_where_registrations_gt_100.arrow", subset)
print(f"make_arrow_points: {stages.num_rows} rows, {subset.num_rows} with registrations > 100")
