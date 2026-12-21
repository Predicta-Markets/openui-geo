"""Write the ward-keyed values fixture as Parquet: one row per ward code with a population count.

The roll-up test (OUG-32) sums these to the two counties of the sample hierarchy. The codes are the
12 `pcode` values of nairobi_wards_sample.geoparquet; `pop` is a fixed rule, 1000 plus 100 per ward
number, so the county sums are known: KE047A (wards 1, 2, 5, 6, 9, 10) is 9300, KE047B (wards 3, 4,
7, 8, 11, 12) is 10500. Synthetic, CC0.

Usage: make_values_fixture.py OUT_DIR   (writes OUT_DIR/nairobi_wards_values_sample.parquet)
"""
import sys
from pathlib import Path

import pyarrow as pa
import pyarrow.parquet as pq

out = Path(sys.argv[1])
codes = [f"KE047{n:03d}" for n in range(1, 13)]
pop = [1000 + 100 * n for n in range(1, 13)]
table = pa.table({"pcode": pa.array(codes, pa.string()), "pop": pa.array(pop, pa.int64())})
pq.write_table(table, out / "nairobi_wards_values_sample.parquet")
