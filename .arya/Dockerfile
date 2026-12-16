# The image of the `workspace` service in .arya/compose.yml: the toolchain Arya runs setup, checks and QA in.
# Node 26 with pnpm for packages/ and examples/, Rust (stable) for server/, Python 3.14 with uv for
# server/raster/, GDAL for format conversion, git, and psql for PostGIS.
# Node 25 and later ship without corepack, so pnpm comes from npm.
FROM node:26-slim AS node
FROM ghcr.io/astral-sh/uv:0.12 AS uv
FROM rust:1-slim-trixie AS rust

FROM python:3.14-slim

COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
COPY --from=uv /uv /uvx /usr/local/bin/
COPY --from=rust /usr/local/rustup /usr/local/rustup
COPY --from=rust /usr/local/cargo/bin /usr/local/cargo-dist/bin

# System packages: libatomic1 for Node 26; build tools, pkg-config, OpenSSL, clang and protobuf for Rust crates
# (DuckDB bundles C++); GDAL for ogr2ogr / gdal_translate (GeoParquet, PMTiles, COG); psql for PostGIS.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      libatomic1 git curl ca-certificates build-essential pkg-config libssl-dev clang protobuf-compiler \
      gdal-bin libgdal-dev postgresql-client jq \
 && rm -rf /var/lib/apt/lists/*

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

WORKDIR /work
CMD ["sleep", "infinity"]
