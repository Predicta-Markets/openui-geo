"""Writes apps/docs/data/kenya-provinces.json (GeoJSON) for the home page maps.

Source: Natural Earth 1:10m admin-1 states and provinces (public domain), Kenya's 8 provinces.
Run once, commit the result:
  curl -sLO https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_admin_1_states_provinces.geojson
  python3 apps/docs/scripts/make-kenya-geojson.py ne_10m_admin_1_states_provinces.geojson apps/docs/data/kenya-provinces.json
"""
import json
import math
import sys

TOLERANCE = 0.02  # degrees, about 2 km: enough for a 400 px wide map


def dist(p, a, b):
    (x, y), (x1, y1), (x2, y2) = p, a, b
    dx, dy = x2 - x1, y2 - y1
    if dx == dy == 0:
        return math.hypot(x - x1, y - y1)
    t = max(0, min(1, ((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy)))
    return math.hypot(x - (x1 + t * dx), y - (y1 + t * dy))


def simplify(pts, tol):
    if len(pts) < 3:
        return pts
    idx, dmax = 0, 0
    for i in range(1, len(pts) - 1):
        d = dist(pts[i], pts[0], pts[-1])
        if d > dmax:
            idx, dmax = i, d
    if dmax <= tol:
        return [pts[0], pts[-1]]
    return simplify(pts[: idx + 1], tol)[:-1] + simplify(pts[idx:], tol)


def ring(r):
    out = simplify([tuple(p[:2]) for p in r], TOLERANCE)
    return [[round(x, 3), round(y, 3)] for x, y in out] if len(out) >= 4 else None


src = json.load(open(sys.argv[1]))
features = []
for f in src["features"]:
    if f["properties"].get("adm0_a3") != "KEN":
        continue
    g = f["geometry"]
    polys = g["coordinates"] if g["type"] == "MultiPolygon" else [g["coordinates"]]
    out = []
    for poly in polys:
        rings = [ring(r) for r in poly]
        if rings[0]:
            out.append([r for r in rings if r])
    features.append(
        {
            "type": "Feature",
            "properties": {"name": f["properties"]["name"]},
            "geometry": {"type": "MultiPolygon", "coordinates": out},
        }
    )
features.sort(key=lambda f: f["properties"]["name"])
json.dump({"type": "FeatureCollection", "features": features}, open(sys.argv[2], "w"), separators=(",", ":"))
