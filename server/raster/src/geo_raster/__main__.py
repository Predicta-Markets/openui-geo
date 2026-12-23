"""Entry point: `python -m geo_raster` or the `geo-raster` script.

Binds 127.0.0.1 unless `GEO_RASTER_HOST` says otherwise, so the sidecar is not reachable from
outside its container by default. The port comes from `GEO_RASTER_PORT` (default 8081).
"""

from __future__ import annotations

import os
from collections.abc import Mapping, MutableMapping

import uvicorn

from geo_raster.app import app
from geo_raster.stats import gdal_s3_settings, s3_access_from_env

DEFAULT_HOST = "127.0.0.1"
DEFAULT_PORT = 8081


def bind_address(env: Mapping[str, str]) -> tuple[str, int]:
    host = env.get("GEO_RASTER_HOST", "").strip() or DEFAULT_HOST
    raw_port = env.get("GEO_RASTER_PORT", "").strip()
    if not raw_port:
        return host, DEFAULT_PORT
    try:
        port = int(raw_port)
    except ValueError as exc:
        raise SystemExit(f"GEO_RASTER_PORT must be a port number, got {raw_port!r}") from exc
    if not 0 < port < 65536:
        raise SystemExit(f"GEO_RASTER_PORT must be between 1 and 65535, got {port}")
    return host, port


def configure_gdal(env: MutableMapping[str, str]) -> None:
    """Point GDAL's `/vsis3` at the configured S3 store, for tiles and statistics alike.

    A value the operator already set is kept.
    """
    for key, value in gdal_s3_settings(s3_access_from_env(env)).items():
        env.setdefault(key, value)


def main() -> None:
    configure_gdal(os.environ)
    host, port = bind_address(os.environ)
    uvicorn.run(app, host=host, port=port)


if __name__ == "__main__":
    main()
