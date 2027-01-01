# syntax=docker/dockerfile:1
#
# OperaLibre server and web app in one image. See docs/docker.md.
#
# The default target builds from source:
#
#   docker build -t operalibre .
#
# Pass --build-arg OPERALIBRE_VERSION=0.5.6 to stamp a release version into the
# server and web app; without it the server reports its crate version and the
# web app reports a development build.
#
# The `release` target packages the server and web app from a published GitHub
# release instead; .github/workflows/docker-image.yml stages them in docker-dist/.

FROM node:22-trixie-slim AS node

# The web build compiles the chapter reader in crates/m4b-chapters to
# WebAssembly, so it needs Rust as well as Node.
FROM rust:1-trixie AS web
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && rustup target add wasm32-unknown-unknown
WORKDIR /src
COPY package.json package-lock.json ./
COPY apps/web/package.json apps/web/
# The root postinstall patches a native file-picker plugin and builds the
# chapter reader.
COPY script/file-picker script/file-picker
COPY script/build_chapter_reader.mjs script/
COPY crates/m4b-chapters crates/m4b-chapters
RUN --mount=type=cache,target=/root/.npm \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/crates/m4b-chapters/target \
    npm ci --no-audit --no-fund
COPY script/dev_proxy.mjs script/
COPY apps/web apps/web
# VITE_API_BASE stays unset: the bundle talks to whichever server serves it.
# Frontend-only updates from Administration would write into the container and
# vanish when it is recreated, so the version marker that enables them is
# removed; the frontend is updated with the image instead.
ARG OPERALIBRE_VERSION
RUN if [ -z "$OPERALIBRE_VERSION" ]; then unset OPERALIBRE_VERSION; fi \
 && OPERALIBRE_PRECOMPRESS=1 npm run build -w @operalibre/web \
 && rm apps/web/dist/VERSION.txt

FROM rust:1-trixie AS server
ARG OPERALIBRE_VERSION
# Lower this on small machines; each compile job can use over 1 GiB of memory.
ARG CARGO_BUILD_JOBS
WORKDIR /src
COPY release/data-compatibility.json release/
COPY apps/shared apps/shared
COPY crates/launcher-health crates/launcher-health
COPY crates/m4b-chapters crates/m4b-chapters
COPY crates/pdf-inspect crates/pdf-inspect
COPY apps/server apps/server
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/apps/server/target \
    if [ -z "$OPERALIBRE_VERSION" ]; then unset OPERALIBRE_VERSION; fi \
 && if [ -z "$CARGO_BUILD_JOBS" ]; then unset CARGO_BUILD_JOBS; fi \
 && cargo build --release --locked --manifest-path apps/server/Cargo.toml \
 && cp apps/server/target/release/operalibre-server /usr/local/bin/operalibre-server

FROM debian:trixie-slim AS runtime
# ffmpeg powers loudness analysis, MP4 faststart conversion, and audio clips.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg \
 && rm -rf /var/lib/apt/lists/* \
 && mkdir -p /data /audiobooks
COPY --chmod=755 release/docker-entrypoint.sh /usr/local/bin/operalibre-entrypoint

# A server.config mounted at /app/server.config overrides these.
ENV OPERALIBRE_DEPLOYMENT_MODE=lan \
    PORT=4920 \
    OPERALIBRE_LIBRARY=/audiobooks \
    OPERALIBRE_DATA_DIR=/data \
    OPERALIBRE_WEB_DIST_DIR=/app/web

WORKDIR /app
EXPOSE 4920
VOLUME ["/data"]
# The entrypoint fixes the data folder's owner, then runs the server as
# PUID:PGID (default 1000:1000).
ENTRYPOINT ["operalibre-entrypoint"]
CMD ["/app/operalibre-server"]

FROM runtime AS release
ARG TARGETARCH
COPY --chmod=755 docker-dist/${TARGETARCH}/operalibre-server /app/operalibre-server
COPY docker-dist/web /app/web

FROM runtime
COPY --from=server /usr/local/bin/operalibre-server /app/operalibre-server
COPY --from=web /src/apps/web/dist /app/web
