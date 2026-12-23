from __future__ import annotations

import io
import json
from pathlib import Path
from typing import Any

import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq
import pytest
import rasterio
import shapely
from fastapi.testclient import TestClient
from rasterio.crs import CRS
from rasterio.transform import from_origin
from shapely.geometry.base import BaseGeometry

from geo_raster.__main__ import configure_gdal
from geo_raster.app import create_app
from geo_raster.stats import (
    S3Access,
    StatsLimits,
    gdal_s3_settings,
    limits_from_env,
    s3_access_from_env,
)

REPO_ROOT = Path(__file__).resolve().parents[3]
TESTDATA = REPO_ROOT / "testdata"
RAINFALL = TESTDATA / "rainfall_sample.tif"
WARDS = TESTDATA / "nairobi_wards_sample.geoparquet"
STATS_PATH = "/stats"
SUMMARY_HEADER = "X-Geo-Raster-Summary"
ALL_STATS = ["mean", "min", "max", "sum", "count", "p10", "p90"]


def write_zones(path: Path, codes: list[str], geoms: list[BaseGeometry], crs: str | None) -> None:
    """A GeoParquet of polygons. `crs` goes into the geo metadata as written (WKT or PROJJSON text)."""
    table = pa.table(
        {
            "pcode": pa.array(codes, type=pa.string()),
            "geometry": pa.array(shapely.to_wkb(geoms), type=pa.binary()),
        }
    )
    column: dict[str, Any] = {"encoding": "WKB", "geometry_types": ["Polygon"]}
    if crs is not None:
        column["crs"] = crs
    geo = {"version": "1.0.0", "primary_column": "geometry", "columns": {"geometry": column}}
    table = table.replace_schema_metadata({b"geo": json.dumps(geo).encode()})
    pq.write_table(table, path)


def make_client(
    tmp_path: Path,
    limits: StatsLimits | None = None,
    s3: S3Access | None = None,
) -> TestClient:
    allowed = tmp_path / "ok"
    allowed.mkdir(exist_ok=True)
    app = create_app(
        [str(TESTDATA), str(allowed)],
        limits or StatsLimits(),
        s3 or S3Access(),
    )
    return TestClient(app)


def body(**overrides: Any) -> dict[str, Any]:
    base: dict[str, Any] = {
        "raster": str(RAINFALL),
        "zones": str(WARDS),
        "zone_field": "pcode",
        "stats": ALL_STATS,
    }
    base.update(overrides)
    return base


def reference(stat_values: np.ndarray, stats: list[str]) -> dict[str, float | int | None]:
    values = stat_values
    out: dict[str, float | int | None] = {}
    for stat in stats:
        if stat == "count":
            out[stat] = int(values.size)
        elif values.size == 0:
            out[stat] = None
        elif stat == "mean":
            out[stat] = float(values.mean())
        elif stat == "min":
            out[stat] = float(values.min())
        elif stat == "max":
            out[stat] = float(values.max())
        elif stat == "sum":
            out[stat] = float(values.sum())
        elif stat == "p10":
            out[stat] = float(np.percentile(values, 10))
        else:
            out[stat] = float(np.percentile(values, 90))
    return out


def test_ward_statistics_match_a_reference_computed_here(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    response = client.post(STATS_PATH, json=body())
    assert response.status_code == 200, response.text
    table = pq.read_table(io.BytesIO(response.content))

    # Reference: every cell of the raster, tested by its centre against each ward polygon.
    with rasterio.open(RAINFALL) as src:
        cells = src.read(1).astype(np.float64)
        t = src.transform
        nodata = src.nodata
        rows, cols = np.mgrid[0 : src.height, 0 : src.width]
    xs = t.c + (cols + 0.5) * t.a
    ys = t.f + (rows + 0.5) * t.e
    valid = np.isfinite(cells)
    if nodata is not None:
        valid &= cells != nodata
    wards = {
        code: geom
        for code, geom in zip(
            pq.read_table(WARDS, columns=["pcode"]).column("pcode").to_pylist(),
            shapely.from_wkb(
                pq.read_table(WARDS, columns=["geometry"]).column("geometry").to_pylist()
            ).tolist(),
            strict=True,
        )
    }

    assert table.column("pcode").to_pylist() == list(wards)
    for row, (code, geom) in enumerate(wards.items()):
        inside = shapely.contains_xy(geom, xs, ys) & valid
        expected = reference(cells[inside], ALL_STATS)
        for stat in ALL_STATS:
            got = table.column(stat)[row].as_py()
            if expected[stat] is None:
                assert got is None, (code, stat)
            else:
                assert got == pytest.approx(expected[stat], rel=1e-6, abs=1e-6), (code, stat)
    # The mean is the figure the ticket asks for; it must have real values in this fixture.
    assert any(v is not None for v in table.column("mean").to_pylist())


def test_result_is_geoparquet_with_zone_geometry_copied_from_the_zones(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    response = client.post(STATS_PATH, json=body(stats=["mean", "count"]))
    assert response.status_code == 200, response.text
    assert response.headers["content-type"].startswith("application/vnd.apache.parquet")
    table = pq.read_table(io.BytesIO(response.content))
    assert table.column_names == ["pcode", "mean", "count", "geometry"]
    assert table.schema.field("count").type == pa.int64()
    assert (
        table.column("geometry").to_pylist() == pq.read_table(WARDS).column("geometry").to_pylist()
    )
    geo = json.loads(table.schema.metadata[b"geo"])
    assert geo["primary_column"] == "geometry"

    summary = json.loads(response.headers[SUMMARY_HEADER])
    assert summary == {
        "zone_count": 12,
        "code_field": "pcode",
        "columns": ["pcode", "mean", "count", "geometry"],
    }


def test_band_must_exist(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    response = client.post(STATS_PATH, json=body(band=2))
    assert response.status_code == 400
    assert "band" in response.json()["detail"]


def test_raster_and_zones_must_both_be_wgs84(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    raster = tmp_path / "ok" / "utm.tif"
    with rasterio.open(
        raster,
        "w",
        driver="GTiff",
        height=4,
        width=4,
        count=1,
        dtype="float32",
        crs=CRS.from_epsg(32737),
        transform=from_origin(780000, 9000000, 100, 100),
    ) as dst:
        dst.write(np.ones((1, 4, 4), dtype=np.float32))
    response = client.post(STATS_PATH, json=body(raster=str(raster)))
    assert response.status_code == 400
    assert "EPSG:4326" in response.json()["detail"]


def test_zones_in_another_crs_are_refused_not_reprojected(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    zones = tmp_path / "ok" / "mercator.geoparquet"
    geoms = shapely.from_wkb(pq.read_table(WARDS).column("geometry").to_pylist()).tolist()
    write_zones(zones, ["A"] * len(geoms), geoms, CRS.from_epsg(3857).to_wkt())
    response = client.post(STATS_PATH, json=body(zones=str(zones)))
    assert response.status_code == 400
    assert "EPSG:4326" in response.json()["detail"]


def test_zones_in_wgs84_with_a_wkt_crs_are_accepted(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    zones = tmp_path / "ok" / "wgs84.geoparquet"
    geoms = shapely.from_wkb(pq.read_table(WARDS).column("geometry").to_pylist()).tolist()
    write_zones(zones, ["A"] * len(geoms), geoms, CRS.from_epsg(4326).to_wkt())
    response = client.post(STATS_PATH, json=body(zones=str(zones), stats=["count"]))
    assert response.status_code == 200, response.text
    assert json.loads(response.headers[SUMMARY_HEADER])["zone_count"] == 12


def test_too_many_zones_is_413(tmp_path: Path) -> None:
    client = make_client(tmp_path, StatsLimits(max_zones=5))
    response = client.post(STATS_PATH, json=body())
    assert response.status_code == 413
    assert "zones" in response.json()["detail"]


def test_too_many_cells_is_413_before_any_read(tmp_path: Path) -> None:
    client = make_client(tmp_path, StatsLimits(max_pixels=100))
    response = client.post(STATS_PATH, json=body())
    assert response.status_code == 413
    assert "cells" in response.json()["detail"]


def test_zones_outside_the_allow_list_are_refused(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    outside = tmp_path / "elsewhere.geoparquet"
    outside.write_bytes(WARDS.read_bytes())
    response = client.post(STATS_PATH, json=body(zones=str(outside)))
    assert response.status_code == 400
    assert "allowed prefix" in response.json()["detail"]


def test_raster_outside_the_allow_list_is_refused(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    response = client.post(STATS_PATH, json=body(raster="/etc/passwd"))
    assert response.status_code == 400


def test_s3_zones_are_refused_when_the_endpoint_is_unset(tmp_path: Path) -> None:
    app = create_app(["s3://openui-geo/", str(TESTDATA)], StatsLimits(), S3Access())
    client = TestClient(app)
    response = client.post(STATS_PATH, json=body(zones="s3://openui-geo/zones/wards.geoparquet"))
    assert response.status_code == 400
    assert "not configured" in response.json()["detail"]


def test_missing_zone_column_is_400(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    response = client.post(STATS_PATH, json=body(zone_field="no_such_column"))
    assert response.status_code == 400


def test_zone_field_clashing_with_a_stat_is_400(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    response = client.post(STATS_PATH, json=body(zone_field="mean"))
    assert response.status_code == 400


@pytest.mark.parametrize(
    "override",
    [
        {"stats": []},
        {"stats": ["median"]},
        {"stats": ["mean", "mean"]},
        {"band": 0},
        {"band": True},
        {"raster": ""},
        {"unexpected": 1},
    ],
)
def test_bad_request_bodies_are_400(tmp_path: Path, override: dict[str, Any]) -> None:
    client = make_client(tmp_path)
    response = client.post(STATS_PATH, json=body(**override))
    assert response.status_code == 400


def test_a_body_that_is_not_json_is_400(tmp_path: Path) -> None:
    client = make_client(tmp_path)
    response = client.post(
        STATS_PATH, content=b"not json", headers={"content-type": "application/json"}
    )
    assert response.status_code == 400


def test_time_limit_stops_the_run_with_504(tmp_path: Path) -> None:
    client = make_client(tmp_path, StatsLimits(timeout_seconds=0.0))
    response = client.post(STATS_PATH, json=body())
    assert response.status_code == 504
    assert response.json()["detail"] == "timeout"


def test_limits_and_s3_settings_come_from_the_environment() -> None:
    env = {
        "GEO_RASTER_STATS_MAX_ZONES": "7",
        "GEO_RASTER_STATS_MAX_PIXELS": "900",
        "GEO_RASTER_STATS_TIMEOUT_SECS": "12.5",
        "GEO_RASTER_S3_ENDPOINT": "http://rustfs:9000",
        "AWS_ACCESS_KEY_ID": "key",
        "AWS_SECRET_ACCESS_KEY": "secret",
    }
    assert limits_from_env(env) == StatsLimits(max_zones=7, max_pixels=900, timeout_seconds=12.5)
    assert limits_from_env({}) == StatsLimits()
    s3 = s3_access_from_env(env)
    assert s3.configured() and s3.endpoint == "http://rustfs:9000"
    assert not s3_access_from_env({}).configured()


def test_the_shared_s3_settings_alone_configure_s3_zones() -> None:
    env = {
        "GEO_S3_ENDPOINT_URL": "http://rustfs:9000",
        "GEO_S3_REGION": "eu-central-1",
        "AWS_ACCESS_KEY_ID": "key",
        "AWS_SECRET_ACCESS_KEY": "secret",
    }
    s3 = s3_access_from_env(env)
    assert s3.configured()
    assert s3.endpoint == "http://rustfs:9000"
    assert s3.region == "eu-central-1"


def test_the_sidecar_s3_endpoint_wins_over_the_shared_one() -> None:
    env = {
        "GEO_RASTER_S3_ENDPOINT": "http://sidecar-s3:9000",
        "GEO_S3_ENDPOINT_URL": "http://rustfs:9000",
        "AWS_ACCESS_KEY_ID": "key",
        "AWS_SECRET_ACCESS_KEY": "secret",
    }
    assert s3_access_from_env(env).endpoint == "http://sidecar-s3:9000"
    assert s3_access_from_env({"GEO_S3_ENDPOINT_URL": "http://rustfs:9000"}).region == "us-east-1"


def test_gdal_reads_s3_from_the_configured_endpoint() -> None:
    s3 = S3Access(endpoint="http://rustfs:9000", region="eu-west-1", access_key="k", secret_key="s")
    settings = gdal_s3_settings(s3)
    assert settings["AWS_S3_ENDPOINT"] == "rustfs:9000"
    assert settings["AWS_HTTPS"] == "NO"
    assert settings["AWS_VIRTUAL_HOSTING"] == "FALSE"
    assert settings["AWS_REGION"] == "eu-west-1"
    # The keys come from the environment, so they are not settings here.
    assert "AWS_ACCESS_KEY_ID" not in settings and "AWS_SECRET_ACCESS_KEY" not in settings


def test_gdal_uses_https_for_an_https_endpoint() -> None:
    s3 = S3Access(endpoint="https://bucket.example.com", access_key="k", secret_key="s")
    assert gdal_s3_settings(s3)["AWS_HTTPS"] == "YES"


def test_gdal_settings_are_empty_for_an_unconfigured_store() -> None:
    assert gdal_s3_settings(S3Access()) == {}
    assert gdal_s3_settings(S3Access(endpoint="http://rustfs:9000")) == {}


def test_main_configures_gdal_without_overriding_the_operator() -> None:
    env = {
        "GEO_S3_ENDPOINT_URL": "http://rustfs:9000",
        "AWS_ACCESS_KEY_ID": "k",
        "AWS_SECRET_ACCESS_KEY": "s",
        "AWS_HTTPS": "YES",
    }
    configure_gdal(env)
    assert env["AWS_S3_ENDPOINT"] == "rustfs:9000"
    assert env["AWS_HTTPS"] == "YES"  # kept: the operator set it
    empty: dict[str, str] = {}
    configure_gdal(empty)
    assert empty == {}
