"""Writes apps/docs/data/kenya-counties.json: SVG paths and values for the diagram on the home page.

Run once and commit the result. Needs shapely 2.1+.

  python3 make-kenya-counties.py counties.geojson density.csv projection.csv apps/docs/data/kenya-counties.json

- counties.geojson: Kenya's 47 counties with `code` and `name` (geoBoundaries, public domain).
- density.csv: `code,density`, people per km2 (WorldPop 2020 counts, CC BY 4.0, summed per county).
- projection.csv: a file in the projection contract. Its growth rates are illustrative, not a forecast.
"""
import csv
import json
import math
import sys

import shapely
from shapely.geometry import shape

WIDTH = 400
TOLERANCE = 0.02  # degrees, about 2 km

counties, density_csv, projection_csv, out = sys.argv[1:5]
features = json.load(open(counties))["features"]
density = {r["code"]: float(r["density"]) for r in csv.DictReader(open(density_csv))}
values = {}
for r in csv.DictReader(open(projection_csv)):
    if r["scenario"] == "baseline" and r["period"] in ("2020", "2030"):
        values.setdefault(r["feature_id"], {})[r["period"]] = float(r["value"])

# A coverage simplification keeps shared borders shared, so no gaps open between counties.
shapes = shapely.coverage_simplify([shapely.make_valid(shape(f["geometry"])) for f in features], TOLERANCE)
min_x, min_y, max_x, max_y = shapely.total_bounds(shapes)
kx = math.cos(math.radians((min_y + max_y) / 2))
scale = WIDTH / ((max_x - min_x) * kx)


def path(geom):
    d = ""
    for poly in getattr(geom, "geoms", [geom]):
        if poly.geom_type != "Polygon" or poly.area < 0.0005:
            continue
        for ring in [poly.exterior, *poly.interiors]:
            pts = [f"{(x - min_x) * kx * scale:.1f},{(max_y - y) * scale:.1f}" for x, y in ring.coords[:-1]]
            d += "M" + "L".join(pts) + "Z"
    return d


rows = []
for f, geom in zip(features, shapes):
    code = f["properties"]["code"]
    v = values[code]
    rows.append(
        {
            "name": f["properties"]["name"],
            "density": round(density[code]),
            "change": round((v["2030"] / v["2020"] - 1) * 100),
            "d": path(geom),
        }
    )
json.dump({"width": WIDTH, "height": round((max_y - min_y) * scale), "counties": rows}, open(out, "w"), separators=(",", ":"))
