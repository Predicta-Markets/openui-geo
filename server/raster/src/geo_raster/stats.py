"""Zonal statistics: one raster band summarised per zone polygon.

`POST /stats` takes a raster source, a zones source (a GeoParquet of polygons), the zone code
field and the statistics to compute. It returns a GeoParquet: the zone code, one column per
statistic, and the zone geometry copied from the zones file (WKB, EPSG:4326). geo-server
registers that file as a table, so the sidecar never returns rows as JSON and geo-server never
computes geometry.

Rules enforced here, before any pixel is read:

- Both sources sit under the allow-list (`resolve_source`), and both are EPSG:4326. Nothing is
  reprojected; a source in any other CRS gets 400.
- The raster's cell count is at most `max_pixels` (413), and the zones file has at most
  `max_zones` rows (413). The zones file is read through its metadata first.
- Zones are processed one at a time. Before each one the elapsed time is checked against
  `timeout_seconds`, and the run stops with 504 `timeout`. The rasterio work is synchronous, so
  without this check it would keep running after geo-server gave up.

A pixel belongs to a zone when its centre is inside the polygon (rasterio's default mask rule).
Nodata and non-finite cells are left out of every statistic.
"""

from __future__ import annotations

import json
import time
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from typing import Any
from urllib.parse import urlsplit

import numpy as np
import pyarrow as pa
import pyarrow.fs as pafs
import pyarrow.parquet as pq
import rasterio
import rasterio.mask
import shapely
from fastapi import HTTPException
from fastapi.responses import Response
from rasterio.crs import CRS
from rasterio.io import DatasetReader
from shapely.errors import GEOSException
from shapely.geometry.base import BaseGeometry

from geo_raster.validation import S3_PREFIX, bad_request, resolve_source

STAT_NAMES: tuple[str, ...] = ("mean", "min", "max", "sum", "count", "p10", "p90")
REQUEST_FIELDS = frozenset({"raster", "zones", "zone_field", "stats", "band"})
GEOMETRY_COLUMN = "geometry"
WGS84_EPSG = 4326
SUMMARY_HEADER = "X-Geo-Raster-Summary"
PARQUET_MEDIA_TYPE = "application/vnd.apache.parquet"

ENV_MAX_ZONES = "GEO_RASTER_STATS_MAX_ZONES"
ENV_MAX_PIXELS = "GEO_RASTER_STATS_MAX_PIXELS"
ENV_TIMEOUT = "GEO_RASTER_STATS_TIMEOUT_SECS"
ENV_S3_ENDPOINT = "GEO_RASTER_S3_ENDPOINT"
# The repository's shared S3 settings (`.env.example`, `docker-compose.yml`, the workspace). The
# sidecar's own variable wins when both are set.
ENV_SHARED_S3_ENDPOINT = "GEO_S3_ENDPOINT_URL"
ENV_SHARED_S3_REGION = "GEO_S3_REGION"


@dataclass(frozen=True)
class StatsLimits:
    max_zones: int = 5000
    max_pixels: int = 50_000_000
    timeout_seconds: float = 60.0


@dataclass(frozen=True)
class S3Access:
    """Credentials for reading `s3://` sources: zones through pyarrow, a raster through GDAL's `/vsis3`.
    Unset means refused."""

    endpoint: str | None = None
    region: str = "us-east-1"
    access_key: str | None = None
    secret_key: str | None = None

    def configured(self) -> bool:
        return bool(self.endpoint and self.access_key and self.secret_key)


@dataclass(frozen=True)
class StatsRequest:
    raster: str
    zones: str
    zone_field: str
    stats: tuple[str, ...]
    band: int


def limits_from_env(env: Mapping[str, str]) -> StatsLimits:
    defaults = StatsLimits()
    return StatsLimits(
        max_zones=_env_int(env, ENV_MAX_ZONES, defaults.max_zones),
        max_pixels=_env_int(env, ENV_MAX_PIXELS, defaults.max_pixels),
        timeout_seconds=_env_float(env, ENV_TIMEOUT, defaults.timeout_seconds),
    )


def s3_access_from_env(env: Mapping[str, str]) -> S3Access:
    endpoint = (
        env.get(ENV_S3_ENDPOINT, "").strip() or env.get(ENV_SHARED_S3_ENDPOINT, "").strip() or None
    )
    region = (
        env.get(ENV_SHARED_S3_REGION, "").strip()
        or env.get("AWS_REGION", "").strip()
        or env.get("AWS_DEFAULT_REGION", "").strip()
        or "us-east-1"
    )
    return S3Access(
        endpoint=endpoint,
        region=region,
        access_key=env.get("AWS_ACCESS_KEY_ID") or None,
        secret_key=env.get("AWS_SECRET_ACCESS_KEY") or None,
    )


def _env_int(env: Mapping[str, str], name: str, default: int) -> int:
    raw = env.get(name, "").strip()
    if not raw:
        return default
    try:
        return int(raw)
    except ValueError as exc:
        raise SystemExit(f"{name} must be a whole number, got {raw!r}") from exc


def _env_float(env: Mapping[str, str], name: str, default: float) -> float:
    raw = env.get(name, "").strip()
    if not raw:
        return default
    try:
        return float(raw)
    except ValueError as exc:
        raise SystemExit(f"{name} must be a number, got {raw!r}") from exc


def too_large(message: str) -> HTTPException:
    return HTTPException(status_code=413, detail=message)


def timeout() -> HTTPException:
    return HTTPException(status_code=504, detail="timeout")


def parse_request(body: object) -> StatsRequest:
    """Check the JSON body's shape. Sources are checked later, against the allow-list."""
    if not isinstance(body, dict):
        raise bad_request("Body must be a JSON object.")
    if set(body) - REQUEST_FIELDS:
        raise bad_request("Body has a field that is not allowed.")
    raster = _text(body, "raster")
    zones = _text(body, "zones")
    zone_field = _text(body, "zone_field")
    stats = body.get("stats")
    if not isinstance(stats, list) or not stats:
        raise bad_request("stats must list one or more statistics.")
    if any(not isinstance(s, str) or s not in STAT_NAMES for s in stats):
        raise bad_request("stats may only contain: " + ", ".join(STAT_NAMES) + ".")
    if len(set(stats)) != len(stats):
        raise bad_request("stats may name each statistic once.")
    band = body.get("band", 1)
    if isinstance(band, bool) or not isinstance(band, int) or band < 1:
        raise bad_request("band must be a band number from 1.")
    if zone_field in stats or zone_field == GEOMETRY_COLUMN:
        raise bad_request("zone_field clashes with an output column.")
    return StatsRequest(
        raster=raster,
        zones=zones,
        zone_field=zone_field,
        stats=tuple(stats),
        band=band,
    )


def _text(body: Mapping[str, Any], key: str) -> str:
    value = body.get(key)
    if not isinstance(value, str) or not value.strip():
        raise bad_request(f"{key} is required.")
    return value


def gdal_options(source: str, s3: S3Access) -> dict[str, str]:
    """GDAL settings for reading `source` from the configured S3 store, or none for a local file.

    GDAL reads `s3://` through AWS defaults (the amazonaws.com endpoint, over https) unless it is told
    otherwise, so a raster in RustFS, MinIO or another S3-compatible store needs the endpoint, the
    scheme and path-style addressing. They are passed for this read only. The keys are not: rasterio
    refuses them as options, and GDAL reads `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY` from the
    process environment, where the sidecar already gets them.
    """
    if not source.startswith(S3_PREFIX) or not s3.configured() or s3.endpoint is None:
        return {}
    endpoint = urlsplit(s3.endpoint)
    return {
        "AWS_S3_ENDPOINT": endpoint.netloc,
        "AWS_HTTPS": "NO" if endpoint.scheme == "http" else "YES",
        "AWS_VIRTUAL_HOSTING": "FALSE",
        "AWS_REGION": s3.region,
    }


def _filesystem(source: str, s3: S3Access) -> tuple[pafs.FileSystem, str]:
    """A pyarrow filesystem and the path within it, for a checked zones source."""
    if not source.startswith(S3_PREFIX):
        return pafs.LocalFileSystem(), source
    if not s3.configured() or s3.endpoint is None:
        raise bad_request("S3 zones are not configured on this sidecar.")
    endpoint = urlsplit(s3.endpoint)
    fs = pafs.S3FileSystem(
        access_key=s3.access_key,
        secret_key=s3.secret_key,
        region=s3.region,
        endpoint_override=endpoint.netloc,
        scheme=endpoint.scheme or "https",
    )
    return fs, source[len(S3_PREFIX) :]


def _geo_metadata(schema: pa.Schema) -> dict[str, Any]:
    raw = (schema.metadata or {}).get(b"geo")
    if raw is None:
        return {}
    try:
        meta = json.loads(raw)
    except ValueError as exc:
        raise bad_request("Zones file has unreadable geometry metadata.") from exc
    return meta if isinstance(meta, dict) else {}


def _check_zone_crs(geo: Mapping[str, Any]) -> None:
    primary = geo.get("primary_column", GEOMETRY_COLUMN)
    columns = geo.get("columns", {})
    column = columns.get(primary, {}) if isinstance(columns, dict) else {}
    crs = column.get("crs") if isinstance(column, dict) else None
    if crs is None:
        # GeoParquet's default is OGC:CRS84, longitude and latitude on WGS 84.
        return
    try:
        parsed = CRS.from_user_input(json.dumps(crs) if isinstance(crs, dict) else crs)
    except Exception as exc:  # rasterio raises several error types for an unreadable CRS
        raise bad_request("Zones file has a CRS that cannot be read.") from exc
    if parsed.to_epsg() != WGS84_EPSG:
        raise bad_request("Zones must be in EPSG:4326.")


@dataclass(frozen=True)
class Zones:
    codes: pa.ChunkedArray
    wkb: list[bytes | None]
    geometries: list[BaseGeometry | None]


def read_zones(source: str, zone_field: str, limits: StatsLimits, s3: S3Access) -> Zones:
    fs, path = _filesystem(source, s3)
    try:
        handle = fs.open_input_file(path)
    except OSError as exc:
        raise bad_request("Zones file cannot be read.") from exc
    with handle:
        parquet = pq.ParquetFile(handle)
        if parquet.metadata.num_rows > limits.max_zones:
            raise too_large(f"Zones file has more than {limits.max_zones} zones.")
        geo = _geo_metadata(parquet.schema_arrow)
        geometry = geo.get("primary_column", GEOMETRY_COLUMN)
        if not isinstance(geometry, str):
            geometry = GEOMETRY_COLUMN
        names = parquet.schema_arrow.names
        if zone_field not in names or geometry not in names:
            raise bad_request(f"Zones file needs the columns {zone_field!r} and {geometry!r}.")
        _check_zone_crs(geo)
        table = parquet.read(columns=[zone_field, geometry])

    wkb = table.column(geometry).to_pylist()
    try:
        geometries = shapely.from_wkb(np.array(wkb, dtype=object)).tolist()
    except GEOSException as exc:
        raise bad_request("Zones geometry cannot be read.") from exc
    return Zones(codes=table.column(zone_field), wkb=wkb, geometries=geometries)


def _zone_values(src: DatasetReader, geom: BaseGeometry | None, band: int) -> np.ndarray:
    if geom is None or geom.is_empty:
        return np.empty(0, dtype=np.float64)
    try:
        cells, _ = rasterio.mask.mask(
            src, [geom.__geo_interface__], crop=True, indexes=[band], filled=False
        )
    except ValueError:
        # rasterio refuses a shape that does not overlap the raster: the zone has no cells.
        return np.empty(0, dtype=np.float64)
    values = np.ma.compressed(cells[0]).astype(np.float64)
    if src.nodata is not None:
        values = values[values != src.nodata]
    return values[np.isfinite(values)]


def _summarise(values: np.ndarray, stats: Sequence[str]) -> dict[str, float | int | None]:
    count = int(values.size)
    out: dict[str, float | int | None] = {}
    for stat in stats:
        if stat == "count":
            out[stat] = count
        elif count == 0:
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


def _check_raster(src: DatasetReader, band: int, limits: StatsLimits) -> None:
    if src.crs is None or src.crs.to_epsg() != WGS84_EPSG:
        raise bad_request("Raster must be in EPSG:4326.")
    if band > src.count:
        raise bad_request(f"Raster has {src.count} band(s), not band {band}.")
    if src.width * src.height > limits.max_pixels:
        raise too_large(f"Raster has more than {limits.max_pixels} cells.")


def _geo_metadata_bytes(geometries: Sequence[BaseGeometry | None]) -> bytes:
    types = sorted({g.geom_type for g in geometries if g is not None})
    meta = {
        "version": "1.0.0",
        "primary_column": GEOMETRY_COLUMN,
        "columns": {
            GEOMETRY_COLUMN: {"encoding": "WKB", "geometry_types": types, "crs": None},
        },
    }
    return json.dumps(meta).encode()


def run_stats(
    req: StatsRequest,
    prefixes: Sequence[str],
    limits: StatsLimits,
    s3: S3Access,
    started: float,
) -> Response:
    raster = resolve_source(req.raster, prefixes)
    zones_source = resolve_source(req.zones, prefixes)
    zones = read_zones(zones_source, req.zone_field, limits, s3)

    values: dict[str, list[float | int | None]] = {stat: [] for stat in req.stats}
    with rasterio.Env(**gdal_options(raster, s3)), rasterio.open(raster) as src:
        _check_raster(src, req.band, limits)
        for geom in zones.geometries:
            if time.monotonic() - started >= limits.timeout_seconds:
                raise timeout()
            summary = _summarise(_zone_values(src, geom, req.band), req.stats)
            for stat in req.stats:
                values[stat].append(summary[stat])

    columns: dict[str, pa.Array] = {req.zone_field: zones.codes.combine_chunks()}
    for stat in req.stats:
        typ = pa.int64() if stat == "count" else pa.float64()
        columns[stat] = pa.array(values[stat], type=typ)
    columns[GEOMETRY_COLUMN] = pa.array(zones.wkb, type=pa.binary())
    table = pa.table(columns)
    table = table.replace_schema_metadata({b"geo": _geo_metadata_bytes(zones.geometries)})

    sink = pa.BufferOutputStream()
    pq.write_table(table, sink)
    summary_header = {
        "zone_count": table.num_rows,
        "code_field": req.zone_field,
        "columns": table.column_names,
    }
    return Response(
        content=sink.getvalue().to_pybytes(),
        media_type=PARQUET_MEDIA_TYPE,
        headers={SUMMARY_HEADER: json.dumps(summary_header)},
    )
