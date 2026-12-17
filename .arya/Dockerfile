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
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      libatomic1 git curl ca-certificates build-essential pkg-config libssl-dev clang protobuf-compiler \
      postgresql-client jq \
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

# sccache, so AryaFactory's runners can cache compiles between runs: the runner points RUSTC_WRAPPER at a
# shim that uses this binary when it's here (and runs rustc as is when it isn't), with SCCACHE_DIR on a
# per-runner volume. The cc crate sends C/C++ through it too, so bundled DuckDB, about 20 minutes of
# cold compile, is built once per runner instead of once per run. Static musl build, checksum pinned.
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
# LOAD (never INSTALL) and runs have no extension mirror. The version must match the `duckdb` crate pinned
# in server/crates/geo-query/Cargo.toml (1.20001.0 bundles DuckDB v2.0.1); geo-query reads GEO_DUCKDB_EXTENSION_DIR.
RUN uv venv --python python3 /tmp/duckdb-venv \
 && uv pip install --python /tmp/duckdb-venv/bin/python --no-cache duckdb==2.0.1 \
 && mkdir -p /opt/duckdb/extensions \
 && /tmp/duckdb-venv/bin/python -c "import duckdb; c = duckdb.connect(); c.execute(\"SET extension_directory='/opt/duckdb/extensions'\"); c.execute('INSTALL spatial')" \
 && chmod -R a+rX /opt/duckdb \
 && rm -rf /tmp/duckdb-venv
ENV GEO_DUCKDB_EXTENSION_DIR=/opt/duckdb/extensions

WORKDIR /work
CMD ["sleep", "infinity"]
