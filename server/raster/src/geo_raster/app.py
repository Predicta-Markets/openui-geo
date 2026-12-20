"""TiTiler sidecar: COG tiles and TileJSON for geo-server.

Internal only. geo-server is the one caller; the process binds 127.0.0.1 (see `__main__`).
Sources come from `GEO_RASTER_ALLOWED_PREFIXES`; a source outside the allow-list gets 400.
`POST /stats` computes zonal statistics (see `geo_raster.stats`).
"""

from __future__ import annotations

import itertools
import os
import time
from collections.abc import Callable, Mapping, Sequence
from typing import Annotated

from fastapi import Depends, FastAPI, Query, Request
from fastapi.responses import Response
from rio_tiler.colormap import ColorMaps
from rio_tiler.colormap import cmap as default_cmap
from starlette.concurrency import run_in_threadpool
from titiler.core.dependencies import create_colormap_dependency
from titiler.core.factory import TilerFactory

from geo_raster.stats import (
    S3Access,
    StatsLimits,
    limits_from_env,
    parse_request,
    run_stats,
    s3_access_from_env,
)
from geo_raster.validation import (
    bad_request,
    check_expression,
    resolve_prefixes,
    resolve_source,
)

ALLOWED_PREFIXES_ENV = "GEO_RASTER_ALLOWED_PREFIXES"

# Placeholder palette until the project palette is specified (OUG-18 open question).
# Three stops, linearly interpolated into the 256 entries TiTiler expects.
_OPENUI_STOPS: list[tuple[float, tuple[int, int, int]]] = [
    (0.0, (238, 244, 251)),
    (0.5, (92, 150, 204)),
    (1.0, (31, 78, 121)),
]


def _openui_colormap() -> dict[int, tuple[int, int, int, int]]:
    table: dict[int, tuple[int, int, int, int]] = {}
    for index in range(256):
        position = index / 255
        for (low_pos, low), (high_pos, high) in itertools.pairwise(_OPENUI_STOPS):
            if low_pos <= position <= high_pos:
                span = high_pos - low_pos
                t = (position - low_pos) / span if span else 0.0
                r, g, b = (round(a + (c - a) * t) for a, c in zip(low, high, strict=True))
                table[index] = (r, g, b, 255)
                break
    return table


def build_colormaps() -> ColorMaps:
    return default_cmap.register({"openui": _openui_colormap()})


def source_dependency(prefixes: Sequence[str]) -> Callable[..., str]:
    """FastAPI dependency that reads `url` and returns the checked source."""

    def source(url: Annotated[str, Query(description="Dataset URL")]) -> str:
        return resolve_source(url, prefixes)

    return source


async def check_expression_param(request: Request) -> None:
    values = request.query_params.getlist("expression")
    if len(values) > 1:
        raise bad_request("Expression may be given once.")
    for value in values:
        check_expression(value)


def create_app(
    allowed_prefixes: Sequence[str],
    stats_limits: StatsLimits | None = None,
    s3: S3Access | None = None,
) -> FastAPI:
    prefixes = resolve_prefixes(allowed_prefixes)
    limits = stats_limits or StatsLimits()
    s3_access = s3 or S3Access()
    app = FastAPI(
        title="geo-raster",
        description="Internal TiTiler sidecar. Not for direct access.",
        dependencies=[Depends(check_expression_param)],
    )
    cog = TilerFactory(
        router_prefix="/cog",
        path_dependency=source_dependency(prefixes),
        colormap_dependency=create_colormap_dependency(build_colormaps()),
    )
    app.include_router(cog.router, prefix="/cog", tags=["Cloud Optimized GeoTIFF"])

    @app.get("/healthz", tags=["Health"])
    def healthz() -> dict[str, str]:
        return {"status": "ok"}

    @app.post("/stats", tags=["Statistics"])
    async def zonal_stats(request: Request) -> Response:
        # Counted from here, so the time limit covers reading the zones as well.
        started = time.monotonic()
        try:
            body = await request.json()
        except ValueError as exc:
            raise bad_request("Body must be JSON.") from exc
        req = parse_request(body)
        return await run_in_threadpool(run_stats, req, prefixes, limits, s3_access, started)

    return app


def prefixes_from_env(env: Mapping[str, str]) -> list[str]:
    raw = env.get(ALLOWED_PREFIXES_ENV, "")
    return [entry for entry in raw.split(",") if entry.strip()]


app = create_app(
    prefixes_from_env(os.environ),
    limits_from_env(os.environ),
    s3_access_from_env(os.environ),
)
