"""Writes the upload fixtures for registration tests: a Shapefile zip in UTM 37S, GeoJSON,
CSV with lat/lon, CSV with WKT and an ASCII grid (turned into a GeoTIFF by make-fixtures.sh).

Standard library only, so it runs with `python3 -I` and adds nothing to the workspace.
Synthetic data, released under CC0. Usage: make_ingest_fixtures.py OUT_DIR WORK_DIR
"""

import csv
import json
import os
import subprocess
import sys
import zipfile

OUT, WORK = sys.argv[1], sys.argv[2]
os.makedirs(OUT, exist_ok=True)
os.makedirs(WORK, exist_ok=True)

# Parcels around Dar es Salaam (about 39.2 E, 6.8 S). That is inside UTM zone 37S, so the
# Shapefile is written in EPSG:32737 and the tests can check that crs_source keeps it.
PARCELS = [
    ("P001", "Kariakoo", 39.270, -6.822),
    ("P002", "Ilala", 39.240, -6.835),
    ("P003", "Temeke", 39.205, -6.880),
]


def square(lon, lat, d=0.006):
    return [[
        [lon, lat], [lon + d, lat], [lon + d, lat + d], [lon, lat + d], [lon, lat],
    ]]


features = [
    {
        "type": "Feature",
        "properties": {"parcel_id": pid, "area_name": name, "households": 40 + i * 7},
        "geometry": {"type": "Polygon", "coordinates": square(lon, lat)},
    }
    for i, (pid, name, lon, lat) in enumerate(PARCELS)
]
geojson_path = os.path.join(WORK, "parcels.geojson")
with open(geojson_path, "w") as f:
    json.dump({"type": "FeatureCollection", "features": features}, f)

# GeoJSON (EPSG:4326), kept as the input of the GeoJSON case.
with open(os.path.join(OUT, "parcels_sample.geojson"), "w") as f:
    json.dump({"type": "FeatureCollection", "features": features}, f)

# Shapefile in UTM 37S: GDAL reprojects the GeoJSON, then the parts are zipped.
shp_dir = os.path.join(WORK, "shp")
os.makedirs(shp_dir, exist_ok=True)
subprocess.run(
    ["ogr2ogr", "-f", "ESRI Shapefile", os.path.join(shp_dir, "parcels.shp"), geojson_path,
     "-t_srs", "EPSG:32737", "-nln", "parcels"],
    check=True,
)
with zipfile.ZipFile(os.path.join(OUT, "parcels_utm37s.zip"), "w", zipfile.ZIP_DEFLATED) as z:
    for name in sorted(os.listdir(shp_dir)):
        z.write(os.path.join(shp_dir, name), arcname=name)

# GeoPackage (EPSG:4326).
gpkg = os.path.join(OUT, "parcels_sample.gpkg")
if os.path.exists(gpkg):
    os.remove(gpkg)
subprocess.run(["ogr2ogr", "-f", "GPKG", gpkg, geojson_path, "-nln", "parcels"], check=True)

# CSV with lat and lon columns: a points layer.
with open(os.path.join(OUT, "clinics_latlon.csv"), "w", newline="") as f:
    w = csv.writer(f)
    w.writerow(["clinic_id", "name", "lat", "lon", "beds"])
    for i in range(40):
        w.writerow([f"C{i:03d}", f"Clinic {i:02d}", f"{-6.80 - i * 0.002:.4f}", f"{39.20 + i * 0.003:.4f}", 10 + i % 7])

# CSV with a WKT column: a vector layer.
with open(os.path.join(OUT, "parcels_wkt.csv"), "w", newline="") as f:
    w = csv.writer(f)
    w.writerow(["parcel_id", "name", "wkt"])
    for pid, name, lon, lat in PARCELS:
        d = 0.006
        ring = f"{lon} {lat}, {lon + d} {lat}, {lon + d} {lat + d}, {lon} {lat + d}, {lon} {lat}"
        w.writerow([pid, name, f"POLYGON(({ring}))"])

# A small ASCII grid; make-fixtures.sh writes it as a plain (not COG) GeoTIFF.
with open(os.path.join(WORK, "plain.asc"), "w") as f:
    f.write("ncols 8\nnrows 6\nxllcorner 39.20\nyllcorner -6.90\ncellsize 0.01\nNODATA_value -9999\n")
    for r in range(6):
        f.write(" ".join(str(10 + r * 8 + c) for c in range(8)) + "\n")
