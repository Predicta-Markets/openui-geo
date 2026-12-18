# One image for a host: geo-server (Rust), the TiTiler raster sidecar, GDAL, tini, one port (8080).
#
# Build from the repository root (the context must see server/ and testdata/):
#   docker build -f server/Dockerfile -t geo-server .
# Context exclusions for this file are in server/Dockerfile.dockerignore.
#
# Base choice: the OSGeo GDAL runtime image, the same tag as .arya/Dockerfile. Debian's gdal-bin has no
# Parquet driver, so it cannot pass the driver assertion in the final stage. The tag is pinned by the
# digest of the index, which has linux/amd64 and linux/arm64 manifests (checked with
# `docker buildx imagetools inspect`). Bump the digest with the base, never the tag alone.
ARG OSGEO_BASE=ghcr.io/osgeo/gdal:ubuntu-full-3.13.3@sha256:2dd0f81ef927ff4c3d4dbe4f73c029dc86d4073974c0564f8e196f6e1412e2e0
ARG RUST_IMAGE=rust:1-slim-trixie
ARG UV_IMAGE=ghcr.io/astral-sh/uv:0.12

FROM ${UV_IMAGE} AS uv

# Stage 1: geo-server. Release build, --locked, with the bundled DuckDB. The binary is copied out of the
# cache mounts in the same RUN, because cache mounts are not part of the layer.
FROM ${RUST_IMAGE} AS build
# DuckDB is bundled C++, so a cold build needs a C++ toolchain and clang. CARGO_BUILD_JOBS caps parallel
# compiles to keep the peak memory of a cold build under a small builder's limit.
ARG CARGO_BUILD_JOBS=4
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config libssl-dev clang protobuf-compiler \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY server/ server/
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/server/target,id=geo-server-target \
    cd server \
 && CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS} cargo build --release --locked -p geo-server \
 && install -D target/release/geo-server /out/geo-server

# Stage 2: the raster sidecar venv, built on the final base so the interpreter path matches at run time.
FROM ${OSGEO_BASE} AS sidecar
COPY --from=uv /uv /usr/local/bin/uv
ENV UV_PYTHON_DOWNLOADS=never \
    UV_LINK_MODE=copy \
    UV_COMPILE_BYTECODE=1
WORKDIR /opt/raster
COPY server/raster/ ./
RUN --mount=type=cache,target=/root/.cache/uv \
    uv sync --frozen --no-dev --no-editable

# Stage 3: the DuckDB spatial extension geo-server loads at start (geo_server::serve refuses to start
# without it). Same recipe and pin as .arya/Dockerfile: the duckdb crate 1.20001.0 bundles DuckDB v2.0.1.
FROM ${OSGEO_BASE} AS duckdb
COPY --from=uv /uv /usr/local/bin/uv
RUN uv venv --python python3 /tmp/duckdb-venv \
 && uv pip install --python /tmp/duckdb-venv/bin/python --no-cache duckdb==2.0.1 \
 && mkdir -p /opt/duckdb/extensions \
 && /tmp/duckdb-venv/bin/python -c "import duckdb; c = duckdb.connect(); c.execute(\"SET extension_directory='/opt/duckdb/extensions'\"); c.execute('INSTALL spatial')" \
 && chmod -R a+rX /opt/duckdb \
 && rm -rf /tmp/duckdb-venv

# Final stage: the runtime. No build tools, no secrets, a non-root user.
FROM ${OSGEO_BASE} AS runtime
ARG DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends tini \
 && rm -rf /var/lib/apt/lists/*

RUN groupadd --system --gid 10001 geo \
 && useradd --system --uid 10001 --gid geo --home-dir /var/lib/geo-server --no-create-home --shell /usr/sbin/nologin geo \
 && mkdir -p /var/lib/geo-server/scratch /var/lib/geo-server/derived /opt/geo/fixtures \
 && chown -R geo:geo /var/lib/geo-server

COPY --from=build /out/geo-server /usr/local/bin/geo-server
COPY --from=sidecar /opt/raster /opt/raster
COPY --from=duckdb /opt/duckdb /opt/duckdb
COPY server/docker/entrypoint.sh /usr/local/bin/geo-entrypoint
# Sample raster for the smoke test and for a first look at the tiles. Hosts mount their own data.
COPY testdata/rainfall_sample.tif /opt/geo/fixtures/rainfall_sample.tif

# Build-time driver assertion, like .arya/Dockerfile: a build that lacks a driver fails here, not in a run.
# The entrypoint needs bash (wait -n) and tini; geo-server must link and print its help.
RUN python3 --version | grep -q '^Python 3\.14\.' \
 && command -v bash ogr2ogr tini >/dev/null \
 && ogrinfo --formats | grep -Eq '^ *Parquet -vector- \(rw' \
 && gdalinfo --formats | grep -Eq '^ *COG -raster- \(.*w' \
 && /opt/raster/.venv/bin/python -c "import geo_raster.app" \
 && geo-server --help >/dev/null \
 && chmod 0755 /usr/local/bin/geo-entrypoint

# Runtime settings that are not secret. Tokens, the database URL and S3 keys come at run time (-e or an
# env file); none has a default here, so no secret is in an image layer.
ENV PATH=/opt/raster/.venv/bin:${PATH} \
    GEO_SERVER_BIND=0.0.0.0:8080 \
    GEO_DUCKDB_EXTENSION_DIR=/opt/duckdb/extensions \
    GEO_SCRATCH_DIR=/var/lib/geo-server/scratch \
    GEO_QUERY_DERIVED_DIR=/var/lib/geo-server/derived \
    GEO_RASTER_ALLOWED_PREFIXES=/opt/geo/fixtures/

WORKDIR /var/lib/geo-server
USER geo:geo
EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=5s --start-period=60s --retries=3 \
  CMD ["python3", "-c", "import urllib.request,sys; sys.exit(0 if urllib.request.urlopen('http://127.0.0.1:8080/health', timeout=4).status == 200 else 1)"]

# tini reaps zombies and forwards signals to the entrypoint, which supervises geo-server and the sidecar.
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/geo-entrypoint"]
