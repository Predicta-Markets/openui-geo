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

# Stage 1: geo-server. Release build, --locked, linked against DuckDB's prebuilt shared library (v2.0.1, the
# version the duckdb crate =1.20001.0 wraps; same pin and checksums as .arya/Dockerfile) instead of compiling
# DuckDB's C++. The library goes to /opt/geo-server/lib and the binary carries that directory as its runpath:
# the OSGeo base ships its own libduckdb.so (v1.5.2, for GDAL) in the system library path, and geo-server
# must never load that one. The binary is copied out of the cache mounts in the same RUN, because cache
# mounts are not part of the layer.
FROM ${RUST_IMAGE} AS build
ARG CARGO_BUILD_JOBS=4
ARG DUCKDB_VERSION=2.0.1
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config libssl-dev clang protobuf-compiler \
    curl ca-certificates \
 && rm -rf /var/lib/apt/lists/*
RUN set -e; arch="$(uname -m)"; \
    case "$arch" in \
      x86_64) plat=amd64; sum=e25502612fed533a243b61f23a2a574daad030e7e88906222a5f0ab30d06769e ;; \
      aarch64) plat=arm64; sum=811e8b4d0226f5e531f583aadc798070ffb33b350e3823be563a2ebeb2c68593 ;; \
      *) echo "no prebuilt DuckDB for $arch" >&2; exit 1 ;; \
    esac; \
    curl -fsSL -o /tmp/libduckdb.tgz "https://github.com/duckdb/duckdb/releases/download/v${DUCKDB_VERSION}/duckdb-shared-libs-linux-${plat}.tar.gz"; \
    echo "$sum  /tmp/libduckdb.tgz" | sha256sum -c -; \
    mkdir -p /tmp/libduckdb /opt/geo-server/lib /opt/geo-server/include; \
    tar -xzf /tmp/libduckdb.tgz -C /tmp/libduckdb; \
    install -m 755 /tmp/libduckdb/libduckdb.so /opt/geo-server/lib/libduckdb.so; \
    install -m 644 /tmp/libduckdb/*.h /opt/geo-server/include/; \
    rm -rf /tmp/libduckdb.tgz /tmp/libduckdb
ENV DUCKDB_LIB_DIR=/opt/geo-server/lib \
    DUCKDB_INCLUDE_DIR=/opt/geo-server/include \
    DUCKDB_DOWNLOAD_LIB=0 \
    RUSTFLAGS="-C link-arg=-Wl,-rpath,/opt/geo-server/lib"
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

# Stage 3: the DuckDB extensions geo-server loads at start: spatial (geo_server::serve refuses to start
# without it) and the h3 community extension (HexLayer's h3_* aggregation; soft at run time, so the build
# fails here instead if it does not install and load). Same recipe and pin as .arya/Dockerfile: the duckdb
# crate 1.20001.0 bundles DuckDB v2.0.1.
FROM ${OSGEO_BASE} AS duckdb
COPY --from=uv /uv /usr/local/bin/uv
RUN uv venv --python python3 /tmp/duckdb-venv \
 && uv pip install --python /tmp/duckdb-venv/bin/python --no-cache duckdb==2.0.1 \
 && mkdir -p /opt/duckdb/extensions \
 && /tmp/duckdb-venv/bin/python -c "import duckdb; c = duckdb.connect(); c.execute(\"SET extension_directory='/opt/duckdb/extensions'\"); c.execute('INSTALL spatial'); c.execute('INSTALL h3 FROM community'); c.execute('LOAD h3'); assert c.execute('SELECT h3_latlng_to_cell(0, 0, 8)').fetchone()[0]" \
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
 && mkdir -p /var/lib/geo-server/scratch /var/lib/geo-server/derived /var/lib/geo-server/boundary-geometry /var/lib/geo-server/query-cache /opt/geo/fixtures \
 && chown -R geo:geo /var/lib/geo-server

COPY --from=build /out/geo-server /usr/local/bin/geo-server
COPY --from=build /opt/geo-server/lib/libduckdb.so /opt/geo-server/lib/libduckdb.so
COPY --from=sidecar /opt/raster /opt/raster
COPY --from=duckdb /opt/duckdb /opt/duckdb
COPY server/docker/entrypoint.sh /usr/local/bin/geo-entrypoint
# Sample raster for the smoke test and for a first look at the tiles. Hosts mount their own data.
COPY testdata/rainfall_sample.tif /opt/geo/fixtures/rainfall_sample.tif

# Build-time driver assertion, like .arya/Dockerfile: a build that lacks a driver fails here, not in a run.
# The entrypoint needs bash (wait -n) and tini; geo-server must link against the pinned DuckDB in
# /opt/geo-server/lib (not the base image's libduckdb.so for GDAL) and print its help.
RUN python3 --version | grep -q '^Python 3\.14\.' \
 && command -v bash ogr2ogr tini setpriv >/dev/null \
 && ogrinfo --formats | grep -Eq '^ *Parquet -vector- \(rw' \
 && ogrinfo --formats | grep -Eq '^ *LIBKML -vector- ' \
 && ogrinfo --formats | grep -Eq '^ *ESRI Shapefile -vector- ' \
 && gdalinfo --formats | grep -Eq '^ *COG -raster- \(.*w' \
 && /opt/raster/.venv/bin/python -c "import geo_raster.app" \
 && ldd /usr/local/bin/geo-server | grep -Eq 'libduckdb\.so => /opt/geo-server/lib/libduckdb\.so' \
 && geo-server --help >/dev/null \
 && chmod 0755 /usr/local/bin/geo-entrypoint

# Runtime settings that are not secret. Tokens, the database URL and S3 keys come at run time (-e or an
# env file); none has a default here, so no secret is in an image layer.
ENV PATH=/opt/raster/.venv/bin:${PATH} \
    GEO_SERVER_BIND=0.0.0.0:8080 \
    GEO_DUCKDB_EXTENSION_DIR=/opt/duckdb/extensions \
    GEO_SCRATCH_DIR=/var/lib/geo-server/scratch \
    GEO_QUERY_DERIVED_DIR=/var/lib/geo-server/derived \
    GEO_BOUNDARY_GEOMETRY_DIR=/var/lib/geo-server/boundary-geometry \
    GEO_QUERY_CACHE_DIR=/var/lib/geo-server/query-cache \
    GEO_RASTER_ALLOWED_PREFIXES=/opt/geo/fixtures/

WORKDIR /var/lib/geo-server
USER geo:geo
EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=5s --start-period=60s --retries=3 \
  CMD ["python3", "-c", "import urllib.request,sys; sys.exit(0 if urllib.request.urlopen('http://127.0.0.1:8080/health', timeout=4).status == 200 else 1)"]

# tini reaps zombies and forwards signals to the entrypoint, which supervises geo-server and the sidecar.
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/geo-entrypoint"]
