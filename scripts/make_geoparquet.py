"""Write the synthetic fixtures: four Parquet files, plus a GeoJSON and an ASCII grid
that make-fixtures.sh turns into PMTiles and a COG. Fixed seed, CC0.

Usage: make_geoparquet.py OUT_DIR WORK_DIR
"""
import json
import random
import sys
from pathlib import Path

import pyarrow as pa
import pyarrow.parquet as pq
from shapely import wkb
from shapely.geometry import Point, box

out, work = Path(sys.argv[1]), Path(sys.argv[2])
rng = random.Random(20240601)

LON0, LAT0, DLON, DLAT = 36.65, -1.40, 0.075, 0.0667  # 4 x 3 grid over Nairobi
COLS, ROWS = 4, 3

GEO_META = json.dumps({
    "version": "1.0.0", "primary_column": "geometry",
    "columns": {"geometry": {"encoding": "WKB", "geometry_types": [], "crs": None}},
}).encode()


def write_geo(path, table, gtype):
    meta = json.loads(GEO_META)
    meta["columns"]["geometry"]["geometry_types"] = [gtype]
    table = table.replace_schema_metadata({b"geo": json.dumps(meta).encode()})
    pq.write_table(table, path, compression="zstd")


wards = []
for i in range(COLS * ROWS):
    c, r = i % COLS, i // COLS
    geom = box(LON0 + c * DLON, LAT0 + r * DLAT, LON0 + (c + 1) * DLON, LAT0 + (r + 1) * DLAT)
    wards.append({
        "pcode": f"KE047{i + 1:03d}",
        "ward_name": f"Sample ward {i + 1}",
        "parent_pcode": "KE047A" if c < 2 else "KE047B",
        "geometry": geom,
    })

write_geo(out / "nairobi_wards_sample.geoparquet", pa.table({
    "pcode": [w["pcode"] for w in wards],
    "ward_name": [w["ward_name"] for w in wards],
    "parent_pcode": [w["parent_pcode"] for w in wards],
    "geometry": [w["geometry"].wkb for w in wards],
}), "Polygon")

# Two parent polygons (counties) that the wards' parent_pcode values name: A covers the first two
# columns of wards, B the last two. Drawn from the same grid, so no random numbers are used.
counties = [
    ("KE047A", "Sample county A", 0, 2),
    ("KE047B", "Sample county B", 2, 4),
]
write_geo(out / "nairobi_counties_sample.geoparquet", pa.table({
    "pcode": [c[0] for c in counties],
    "county_name": [c[1] for c in counties],
    "geometry": [box(LON0 + c0 * DLON, LAT0, LON0 + c1 * DLON, LAT0 + ROWS * DLAT).wkb for _, _, c0, c1 in counties],
}), "Polygon")

pts = []
for i in range(500):
    pts.append(Point(LON0 + rng.random() * DLON * COLS, LAT0 + rng.random() * DLAT * ROWS))
write_geo(out / "stages_sample.geoparquet", pa.table({
    "stage_id": [f"S{i + 1:04d}" for i in range(500)],
    "registrations": [rng.randint(5, 400) for _ in range(500)],
    "geometry": [p.wkb for p in pts],
}), "Point")

rows = {k: [] for k in ("feature_id", "period", "scenario", "value", "low", "high", "is_projected", "method")}
scen_growth = {"baseline": 0.04, "low": 0.01, "high": 0.08}
for w in wards:
    base = rng.uniform(100, 1000)
    for scen, g in scen_growth.items():
        for year in range(2019, 2031):
            projected = year >= 2025
            if projected:
                v = base * (1.03 ** 5) * (1 + g) ** (year - 2024)
                spread = 0.05 * (year - 2024)
            else:
                v = base * 1.03 ** (year - 2019)
                spread = 0.0
            rows["feature_id"].append(w["pcode"])
            rows["period"].append(str(year))
            rows["scenario"].append(scen)
            rows["value"].append(round(v, 2))
            rows["low"].append(round(v * (1 - spread), 2) if projected else None)
            rows["high"].append(round(v * (1 + spread), 2) if projected else None)
            rows["is_projected"].append(projected)
            rows["method"].append("synthetic growth" if projected else "observed")
pq.write_table(pa.table(rows), out / "projection_sample.parquet", compression="zstd")

work.mkdir(parents=True, exist_ok=True)
(work / "wards.geojson").write_text(json.dumps({
    "type": "FeatureCollection",
    "features": [{
        "type": "Feature",
        "properties": {k: w[k] for k in ("pcode", "ward_name", "parent_pcode")},
        "geometry": json.loads(json.dumps(w["geometry"].__geo_interface__)),
    } for w in wards],
}))

# Rainfall grid, 48 x 36 cells over the same extent.
nx, ny = 48, 36
cell = DLON * COLS / nx
lines = [f"ncols {nx}", f"nrows {ny}", f"xllcorner {LON0}", f"yllcorner {LAT0}",
         f"cellsize {cell}", "NODATA_value -9999"]
for y in range(ny):
    lines.append(" ".join(str(round(40 + 60 * (y / ny) + 20 * (x / nx) + rng.random() * 5, 1)) for x in range(nx)))
(work / "rainfall.asc").write_text("\n".join(lines) + "\n")
