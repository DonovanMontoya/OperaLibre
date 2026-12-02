# syntax=docker/dockerfile:1
#
# OperaLibre server and web app in one image. See docs/docker.md.
#
#   docker compose up -d --build
#
# Pass --build-arg OPERALIBRE_VERSION=0.5.6 to stamp a release version into the
# server and web app; without it the server reports its crate version and the
# web app reports a development build.

FROM node:22-trixie-slim AS web
ARG OPERALIBRE_VERSION
WORKDIR /src
COPY package.json package-lock.json ./
COPY apps/web/package.json apps/web/
# The root postinstall patches a native file-picker plugin.
COPY script/file-picker script/file-picker
RUN npm ci --no-audit --no-fund
COPY script/dev_proxy.mjs script/
COPY apps/web apps/web
# VITE_API_BASE stays unset: the bundle talks to whichever server serves it.
# Frontend-only updates from Administration would write into the container and
# vanish when it is recreated, so the version marker that enables them is
# removed; the frontend is updated with the image instead.
RUN if [ -z "$OPERALIBRE_VERSION" ]; then unset OPERALIBRE_VERSION; fi \
 && npm run build -w @operalibre/web \
 && rm apps/web/dist/VERSION.txt

FROM rust:1-trixie AS server
ARG OPERALIBRE_VERSION
# Lower this on small machines; each compile job can use over 1 GiB of memory.
ARG CARGO_BUILD_JOBS
WORKDIR /src
COPY release release
COPY apps/shared apps/shared
COPY apps/server apps/server
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/apps/server/target \
    if [ -z "$OPERALIBRE_VERSION" ]; then unset OPERALIBRE_VERSION; fi \
 && if [ -z "$CARGO_BUILD_JOBS" ]; then unset CARGO_BUILD_JOBS; fi \
 && cargo build --release --locked --manifest-path apps/server/Cargo.toml \
 && cp apps/server/target/release/operalibre-server /usr/local/bin/operalibre-server

FROM debian:trixie-slim
# ffmpeg powers loudness analysis, MP4 faststart conversion, and audio clips.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 1000 --user-group --no-create-home operalibre \
 && mkdir -p /data /audiobooks \
 && chown operalibre:operalibre /data /audiobooks
COPY --from=server /usr/local/bin/operalibre-server /app/operalibre-server
COPY --from=web /src/apps/web/dist /app/web

# A server.config mounted at /app/server.config overrides these.
ENV OPERALIBRE_DEPLOYMENT_MODE=lan \
    PORT=4920 \
    OPERALIBRE_LIBRARY=/audiobooks \
    OPERALIBRE_DATA_DIR=/data \
    OPERALIBRE_WEB_DIST_DIR=/app/web

WORKDIR /app
USER operalibre
EXPOSE 4920
VOLUME ["/data"]
CMD ["/app/operalibre-server"]
