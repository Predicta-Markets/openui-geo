# The image of the `workspace` service in .arya/compose.yml: the toolchain Arya runs setup, checks and QA in.
# Node 26 with pnpm for packages/ and examples/, Rust (stable) for server/, Python 3.14 with uv for
# server/raster/, GDAL for format conversion, git, and psql for PostGIS.
# Node 25 and later ship without corepack, so pnpm comes from npm.
# The base is OSGeo's GDAL image, not python:3.14-slim plus Debian's gdal-bin: Debian builds GDAL
# without the Arrow/Parquet driver (no libgdal-arrow-parquet package), so it cannot write GeoParquet.
# ubuntu-full is Ubuntu 26.04 with Python 3.14 as python3 and GDAL built with Parquet and PMTiles.
FROM node:26-slim AS node
FROM ghcr.io/astral-sh/uv:0.12 AS uv
FROM rust:1-slim-trixie AS rust
# Docker CLI with the buildx and compose plugins (static binaries), for cards that build or run images.
# The daemon is the `docker` service in .arya/compose.yml (Docker-in-Docker), reached through DOCKER_HOST.
FROM docker:29-cli AS docker

FROM ghcr.io/osgeo/gdal:ubuntu-full-3.13.3

COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
COPY --from=uv /uv /uvx /usr/local/bin/
COPY --from=rust /usr/local/rustup /usr/local/rustup
COPY --from=rust /usr/local/cargo/bin /usr/local/cargo-dist/bin
COPY --from=docker /usr/local/bin/docker /usr/local/bin/docker
COPY --from=docker /usr/local/libexec/docker/cli-plugins /usr/local/libexec/docker/cli-plugins
RUN docker --version && docker buildx version && docker compose version

# System packages: libatomic1 for Node 26; build tools, pkg-config, OpenSSL, clang and protobuf for Rust crates
# (DuckDB bundles C++); psql for PostGIS. GDAL (ogr2ogr / gdal_translate) comes with the base image.
# The last three are the shared libraries Playwright's chromium headless shell needs and the base image lacks
# (example host app browser tests, OUG-14); Ubuntu 26.04 names them with the t64 suffix.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      libatomic1 git curl ca-certificates build-essential pkg-config libssl-dev clang protobuf-compiler \
      postgresql-client jq \
      libatk-bridge2.0-0t64 libatspi2.0-0t64 libxkbcommon0 \
 && rm -rf /var/lib/apt/lists/*

# Fail the build, not a run, when a driver the ingest code needs is missing or read-only.
RUN python3 --version | grep -q '^Python 3\.14\.' \
 && ogrinfo --formats | grep -Eq '^ *Parquet -vector- \(rw' \
 && ogrinfo --formats | grep -Eq '^ *PMTiles -vector- \(rw' \
 && gdalinfo --formats | grep -Eq '^ *COG -raster- \(.*w'

RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
 && node --version \
 && npm install -g --prefix /usr/local pnpm@10

# Caches live on the shared arya-cache volume; the run's uid is not known at build time, so the folders are open.
# The Rust toolchain stays in the image (RUSTUP_HOME); crate downloads go to the cache (CARGO_HOME).
# Build output stays in the clone (server/target) so concurrent runs never share a target dir.
ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/cache/cargo \
    CARGO_INCREMENTAL=0 \
    CARGO_TERM_COLOR=never \
    UV_CACHE_DIR=/cache/uv \
    UV_PYTHON_DOWNLOADS=never \
    UV_LINK_MODE=copy \
    HOME=/cache/home \
    npm_config_store_dir=/cache/pnpm-store \
    NPM_CONFIG_PREFIX=/cache/npm-global \
    PATH=/cache/npm-global/bin:/cache/cargo/bin:/usr/local/cargo-dist/bin:$PATH
RUN mkdir -p /cache/cargo /cache/uv /cache/home /cache/pnpm-store /cache/npm-global \
 && chmod -R 1777 /cache /usr/local/rustup \
 && rustup default stable \
 && rustup component add clippy rustfmt \
 && rustc --version && cargo --version && ogr2ogr --version

# DuckDB's prebuilt shared library (v2.0.1, the same build as the spatial extension below), so the duckdb
# crate links it instead of compiling DuckDB's C++: a cold build of server/ drops from 16-20 minutes to about
# 2.5. In /usr/local/lib so tests and `cargo run` find it without LD_LIBRARY_PATH. DUCKDB_DOWNLOAD_LIB=0
# keeps the crate from downloading its own copy. Checksums pinned; the version must match the `duckdb`
# crate pinned in server/crates/geo-query/Cargo.toml.
ARG DUCKDB_VERSION=2.0.1
RUN set -e; arch="$(uname -m)"; \
    case "$arch" in \
      x86_64) plat=amd64; sum=e25502612fed533a243b61f23a2a574daad030e7e88906222a5f0ab30d06769e ;; \
      aarch64) plat=arm64; sum=811e8b4d0226f5e531f583aadc798070ffb33b350e3823be563a2ebeb2c68593 ;; \
      *) echo "no prebuilt DuckDB for $arch" >&2; exit 1 ;; \
    esac; \
    curl -fsSL -o /tmp/libduckdb.tgz "https://github.com/duckdb/duckdb/releases/download/v${DUCKDB_VERSION}/duckdb-shared-libs-linux-${plat}.tar.gz"; \
    echo "$sum  /tmp/libduckdb.tgz" | sha256sum -c -; \
    mkdir -p /tmp/libduckdb; tar -xzf /tmp/libduckdb.tgz -C /tmp/libduckdb; \
    install -m 755 /tmp/libduckdb/libduckdb.so /usr/local/lib/libduckdb.so; \
    install -m 644 /tmp/libduckdb/*.h /usr/local/include/; \
    rm -rf /tmp/libduckdb.tgz /tmp/libduckdb; \
    ldconfig
ENV DUCKDB_LIB_DIR=/usr/local/lib \
    DUCKDB_INCLUDE_DIR=/usr/local/include \
    DUCKDB_DOWNLOAD_LIB=0

# sccache, so AryaFactory's runners can cache compiles between runs: the runner points RUSTC_WRAPPER at a
# shim that uses this binary when it's here (and runs rustc as is when it isn't), with SCCACHE_DIR on a
# per-runner volume. Static musl build, checksum pinned.
ARG SCCACHE_VERSION=0.21.0
RUN set -e; arch="$(uname -m)"; \
    case "$arch" in \
      x86_64) sum=178e37c0b0d48f8f95f72b6ea9e1f2c1327be93822dc98de36d25c851dc65c80 ;; \
      aarch64) sum=3665b29aa28a6bf40eb13cbc559a0597822d3cf6c868015de1dacd8372266918 ;; \
      *) echo "no sccache build for $arch" >&2; exit 1 ;; \
    esac; \
    name="sccache-v${SCCACHE_VERSION}-${arch}-unknown-linux-musl"; \
    curl -fsSL -o /tmp/sccache.tgz "https://github.com/mozilla/sccache/releases/download/v${SCCACHE_VERSION}/${name}.tar.gz"; \
    echo "$sum  /tmp/sccache.tgz" | sha256sum -c -; \
    tar -xzf /tmp/sccache.tgz -C /tmp; \
    install -m 755 "/tmp/${name}/sccache" /usr/local/bin/sccache; \
    rm -rf /tmp/sccache.tgz "/tmp/${name}"; \
    sccache --version

# Inside the workspace, `ws <command>` just runs the command, so commands and probes written for the
# host's `ws` wrapper (e.g. `ws psql ...`) also work when they run in this container directly.
RUN printf '#!/bin/sh\n[ "$#" -gt 0 ] || set -- bash\nexec "$@"\n' > /usr/local/bin/ws \
 && chmod 755 /usr/local/bin/ws \
 && ws true

# DuckDB's spatial extension for geo-query, downloaded at build time because the server only ever runs
# LOAD (never INSTALL) and runs have no extension mirror. h3 (community) is for HexLayer's H3 aggregation
# (OUG-21); a missing h3 build warns instead of failing the image, so other runs keep working. The version must match the `duckdb` crate pinned
# in server/crates/geo-query/Cargo.toml (1.20001.0 bundles DuckDB v2.0.1); geo-query reads GEO_DUCKDB_EXTENSION_DIR.
RUN uv venv --python python3 /tmp/duckdb-venv \
 && uv pip install --python /tmp/duckdb-venv/bin/python --no-cache duckdb==2.0.1 \
 && mkdir -p /opt/duckdb/extensions \
 && /tmp/duckdb-venv/bin/python -c "import duckdb; c = duckdb.connect(); c.execute(\"SET extension_directory='/opt/duckdb/extensions'\"); c.execute('INSTALL spatial')" \
 && { /tmp/duckdb-venv/bin/python -c "import duckdb; c = duckdb.connect(); c.execute(\"SET extension_directory='/opt/duckdb/extensions'\"); c.execute('INSTALL h3 FROM community'); c.execute('LOAD h3'); print(c.execute('SELECT h3_latlng_to_cell(0.0, 0.0, 5)').fetchone())" \
      || echo "WARNING: DuckDB's h3 community extension did not install; HexLayer (OUG-21) needs it" >&2; } \
 && chmod -R a+rX /opt/duckdb \
 && rm -rf /tmp/duckdb-venv
ENV GEO_DUCKDB_EXTENSION_DIR=/opt/duckdb/extensions

WORKDIR /work
CMD ["sleep", "infinity"]
