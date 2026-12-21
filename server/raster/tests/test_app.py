from __future__ import annotations

from pathlib import Path

import pytest
from fastapi import FastAPI, HTTPException
from fastapi.testclient import TestClient

from geo_raster.__main__ import bind_address
from geo_raster.app import create_app
from geo_raster.validation import check_expression, resolve_source

REPO_ROOT = Path(__file__).resolve().parents[3]
FIXTURE = REPO_ROOT / "testdata" / "rainfall_sample.tif"
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
TILE_PATH = "/cog/tiles/WebMercatorQuad/0/0/0"
TILEJSON_PATH = "/cog/WebMercatorQuad/tilejson.json"


@pytest.fixture(scope="module")
def app() -> FastAPI:
    return create_app([str(FIXTURE.parent)])


@pytest.fixture(scope="module")
def client(app: FastAPI) -> TestClient:
    return TestClient(app)


def test_health(client: TestClient) -> None:
    response = client.get("/healthz")
    assert response.status_code == 200
    assert response.json() == {"status": "ok"}


def test_tile_renders_png_with_named_colormap(client: TestClient) -> None:
    response = client.get(
        "/cog/tiles/WebMercatorQuad/0/0/0",
        params={"url": str(FIXTURE), "colormap_name": "blues", "rescale": "0,100"},
    )
    assert response.status_code == 200
    assert response.headers["content-type"] == "image/png"
    assert response.content.startswith(PNG_SIGNATURE)


def test_custom_openui_colormap_resolves(client: TestClient) -> None:
    response = client.get(
        "/cog/tiles/WebMercatorQuad/0/0/0",
        params={"url": str(FIXTURE), "colormap_name": "openui", "rescale": "0,100"},
    )
    assert response.status_code == 200
    assert response.content.startswith(PNG_SIGNATURE)


def test_tilejson_is_served(client: TestClient) -> None:
    response = client.get(TILEJSON_PATH, params={"url": str(FIXTURE)})
    assert response.status_code == 200
    body = response.json()
    assert "tilejson" in body
    assert "minzoom" in body and "maxzoom" in body


def test_disallowed_path_is_rejected(client: TestClient) -> None:
    response = client.get(TILE_PATH, params={"url": "/etc/passwd"})
    assert response.status_code == 400


def test_dotdot_escape_is_rejected(client: TestClient) -> None:
    escape = f"{FIXTURE.parent}/../README.md"
    response = client.get(TILE_PATH, params={"url": escape})
    assert response.status_code == 400


def test_url_scheme_is_rejected(client: TestClient) -> None:
    response = client.get(TILE_PATH, params={"url": f"file://{FIXTURE}"})
    assert response.status_code == 400


def test_https_url_is_rejected_by_the_route(client: TestClient) -> None:
    # Registered http(s) rasters never reach GDAL: the sidecar refuses them before any read.
    response = client.get(TILE_PATH, params={"url": "https://example.com/rainfall.tif"})
    assert response.status_code == 400


@pytest.mark.parametrize(
    "url",
    [
        "http://example.com/rainfall.tif",
        "https://example.com/rainfall.tif",
        "https://127.0.0.1/rainfall.tif",
        "/vsicurl/http://example.com/rainfall.tif",
        "/vsicurl/https://example.com/rainfall.tif",
        "/vsicurl/https://localhost/rainfall.tif",
        "/vsicurl/" + str(FIXTURE),
        f"file://{FIXTURE}",
    ],
)
def test_resolve_source_refuses_http_and_gdal_virtual_urls(url: str) -> None:
    # Any `://` other than an allow-listed s3:// prefix is refused, so GDAL is never given an
    # http(s) URL or a /vsicurl/ path and never follows a redirect or resolves a host itself.
    # If this scheme check is loosened, these cases must fail and pinning must be added first.
    with pytest.raises(HTTPException) as excinfo:
        resolve_source(url, [str(FIXTURE.parent)])
    assert excinfo.value.status_code == 400


def test_resolve_source_refuses_s3_outside_its_prefix() -> None:
    with pytest.raises(HTTPException) as excinfo:
        resolve_source("s3://other-bucket/rainfall.tif", ["s3://openui-geo/"])
    assert excinfo.value.status_code == 400


@pytest.mark.parametrize(
    "expression",
    [
        "__import__('os')",
        "b1; b2",
        "b1 * abs(b2)",
        "b1 . b2",
        "x1 + 1",
        "b1 ** 2",
        "1e5",
        "b1 " * 100,
    ],
)
def test_bad_expression_tokens_are_rejected(client: TestClient, expression: str) -> None:
    response = client.get(TILE_PATH, params={"url": str(FIXTURE), "expression": expression})
    assert response.status_code == 400


def test_good_expression_passes_the_check(client: TestClient) -> None:
    response = client.get(
        TILE_PATH, params={"url": str(FIXTURE), "expression": "(b1 - b1) / 2 + 1"}
    )
    assert response.status_code != 400


def test_repeated_expression_is_rejected(client: TestClient) -> None:
    response = client.get(
        TILE_PATH,
        params=[("url", str(FIXTURE)), ("expression", "b1"), ("expression", "b1")],
    )
    assert response.status_code == 400


def test_expression_token_rules() -> None:
    check_expression("b1 + 2.5 * (b10 - 3) / 4")
    for bad in ["", "   ", "b", "1..2", "b1 & b2", "é"]:
        with pytest.raises(HTTPException):
            check_expression(bad)


def test_resolve_source_checks_prefix_after_resolving(tmp_path: Path) -> None:
    allowed = tmp_path / "allowed"
    allowed.mkdir()
    target = allowed / "a.tif"
    target.write_bytes(b"")
    assert resolve_source(str(target), [str(allowed.resolve())]) == str(target.resolve())
    with pytest.raises(HTTPException):
        resolve_source(str(tmp_path / "other.tif"), [str(allowed.resolve())])


def test_no_prefixes_means_no_sources(client_no_prefix: TestClient) -> None:
    response = client_no_prefix.get(TILE_PATH, params={"url": str(FIXTURE)})
    assert response.status_code == 400


@pytest.fixture(scope="module")
def client_no_prefix() -> TestClient:
    return TestClient(create_app([]))


def test_default_bind_is_localhost() -> None:
    assert bind_address({}) == ("127.0.0.1", 8081)


def test_host_changes_only_with_explicit_env() -> None:
    assert bind_address({"GEO_RASTER_HOST": "0.0.0.0"}) == ("0.0.0.0", 8081)
    assert bind_address({"GEO_RASTER_PORT": "9000"}) == ("127.0.0.1", 9000)
