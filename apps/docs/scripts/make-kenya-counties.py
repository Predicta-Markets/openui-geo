"""Writes apps/docs/data/kenya-counties.json: the counties, population grid and towns of the home page schematic.

Run once and commit the result. Needs shapely 2.1+, numpy and rasterio.

  python3 make-kenya-counties.py counties.geojson density.csv projection.csv population.tif places.geojson \\
    apps/docs/data/kenya-counties.json

- counties.geojson: Kenya's 47 counties with `code` and `name` (geoBoundaries, public domain).
- density.csv: `code,density`, people per km2 (WorldPop 2020 counts, CC BY 4.0, summed per county).
- projection.csv: a file in the projection contract. Its growth rates are illustrative, not a forecast.
- population.tif: WorldPop 2020 people per 1 km cell (CC BY 4.0), summed here into cells of about 37 km.
- places.geojson: Natural Earth populated places (public domain).
"""
import csv
import json
import math
import sys

import numpy as np
import rasterio
import shapely
from shapely.geometry import shape

WIDTH = 400
TOLERANCE = 0.02  # degrees, about 2 km
CELL = 40  # raster cells of 1 km on each side of a drawn cell

counties, density_csv, projection_csv, population, places, out = sys.argv[1:7]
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

def project(lon, lat):
    return [round((lon - min_x) * kx * scale, 1), round((max_y - lat) * scale, 1)]


# The grid: [x, y, class], where the class is 0 to 4 on a log scale of people per cell.
with rasterio.open(population) as src:
    people, t = np.where(src.read(1) == src.nodata, np.nan, src.read(1)), src.transform
country = shapely.union_all(shapes)
cells = []
for r in range(0, people.shape[0] - CELL + 1, CELL):
    for c in range(0, people.shape[1] - CELL + 1, CELL):
        block = people[r : r + CELL, c : c + CELL]
        lon, lat = t * (c + CELL / 2, r + CELL / 2)
        if not country.contains(shapely.Point(lon, lat)) or np.isnan(block).all():
            continue
        klass = int(np.digitize(np.nansum(block), [3e3, 2e4, 1e5, 4e5]))
        cells.append([*project(*(t * (c, r))), klass])
size = round(CELL * t.a * kx * scale, 1), round(CELL * t.a * scale, 1)

towns = sorted(
    (f["properties"] for f in json.load(open(places))["features"] if f["properties"]["adm0_a3"] == "KEN"),
    key=lambda p: -p["pop_max"],
)[:16]
json.dump(
    {
        "width": WIDTH,
        "height": round((max_y - min_y) * scale),
        "counties": rows,
        "cellSize": size,
        "cells": cells,
        "towns": [{"name": p["name"], "population": p["pop_max"], "at": project(p["longitude"], p["latitude"])} for p in towns],
    },
    open(out, "w"),
    separators=(",", ":"),
)
