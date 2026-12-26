# syntax=docker/dockerfile:1
#
# The OperaLibre server and web app in Blood, in one image. It takes the same folders, settings and compose.yaml as the
# usual image; see docs/docker.md. From the top of a checkout:
#
#   docker build -t operalibre-blood -f apps/server-blood/Dockerfile .
#
# Pass --build-arg OPERALIBRE_VERSION=0.5.6 to stamp a release version. Blood has a compiler for 64-bit Intel and AMD
# processors only, so this builds there. The `release` target packages programs that were built before, for ARM as well:
# it expects them and the web app in docker-dist/, as .github/workflows/docker-image.yml lays them out, with
# operalibre-entrypoint beside each server.

FROM node:22-trixie-slim AS node

# The stylesheets, fonts and pictures come from the web app's own build, which needs Rust as well as Node.
FROM rust:1-trixie AS react
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && rustup target add wasm32-unknown-unknown
WORKDIR /src
COPY package.json package-lock.json ./
COPY apps/web/package.json apps/web/
COPY script/file-picker script/file-picker
COPY script/build_chapter_reader.mjs script/
COPY crates/m4b-chapters crates/m4b-chapters
RUN --mount=type=cache,target=/root/.npm \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/crates/m4b-chapters/target \
    npm ci --no-audit --no-fund
COPY script/dev_proxy.mjs script/
COPY apps/web apps/web
ARG OPERALIBRE_VERSION
RUN if [ -z "$OPERALIBRE_VERSION" ]; then unset OPERALIBRE_VERSION; fi \
 && npm run build -w @operalibre/web

# rustls, for requests to other services, stays Rust. Debian 12, as Debian 13's C library is newer than that of the next stage.
FROM rust:1-bookworm AS shield
WORKDIR /src/apps/server-blood/shield
COPY apps/server-blood/shield ./
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    CARGO_TARGET_DIR=/target ./build.sh

# Ubuntu, because Blood refuses Debian 13's C headers: some of them are links that lead out of their folder.
FROM ubuntu:24.04 AS blood
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates clang-19 git lld-19 \
 && rm -rf /var/lib/apt/lists/*
ADD --checksum=sha256:1ed9c1a22f26a5de04901a0cd2ac4e5dc86fc74dc1151231d30cc01f88a1b9c8 \
    https://github.com/anomalyco/blood/releases/download/v0.0.19/blood-0.0.19-linux-x86_64.tar.gz /blood.tar.gz
RUN mkdir /opt/blood && tar -xzf /blood.tar.gz -C /opt/blood && rm /blood.tar.gz
COPY --from=node /usr/local/bin/node /usr/local/bin/node
# Without BLOOD_CPU the programs would stop at once on processors without AVX2.
ENV PATH=/opt/blood:/usr/lib/llvm-19/bin:$PATH \
    BLOOD_STD_STORE=/opt/blood/std-store \
    BLOOD_CPU=generic
ARG OPERALIBRE_VERSION
WORKDIR /src/apps/server-blood
COPY apps/server-blood ./
COPY --from=shield /src/apps/server-blood/shield/lib shield/lib
RUN if [ -n "$OPERALIBRE_VERSION" ]; then ./set_version.sh "$OPERALIBRE_VERSION"; fi \
 && blood pkg fetch \
 && blood build operalibre.main --release -o /out/operalibre-server \
 && blood build container.main --release -o /out/operalibre-entrypoint
WORKDIR /src/apps/web-blood
COPY apps/web-blood ./
COPY --from=react /src/apps/web/dist /react
# Frontend-only updates would vanish when the container is made anew, so the version marker that enables them is removed.
RUN OPERALIBRE_PRECOMPRESS=1 ./build.sh /out/web /react \
 && rm -f /out/web/VERSION.txt*

FROM debian:trixie-slim AS runtime
# ffmpeg powers loudness analysis, MP4 faststart conversion, and audio clips.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg \
 && rm -rf /var/lib/apt/lists/* \
 && mkdir -p /data /audiobooks

# A server.config mounted at /app/server.config overrides these.
ENV OPERALIBRE_DEPLOYMENT_MODE=lan \
    PORT=4920 \
    OPERALIBRE_LIBRARY=/audiobooks \
    OPERALIBRE_DATA_DIR=/data \
    OPERALIBRE_WEB_DIST_DIR=/app/web

WORKDIR /app
EXPOSE 4920
VOLUME ["/data"]
# The entrypoint fixes the data folder's owner, then runs the server as PUID:PGID (default 1000:1000).
ENTRYPOINT ["operalibre-entrypoint"]
CMD ["/app/operalibre-server"]

FROM runtime AS release
ARG TARGETARCH
COPY --chmod=755 docker-dist/${TARGETARCH}/operalibre-entrypoint /usr/local/bin/
COPY --chmod=755 docker-dist/${TARGETARCH}/operalibre-server /app/
COPY docker-dist/web /app/web

FROM runtime
COPY --from=blood /out/operalibre-entrypoint /usr/local/bin/
COPY --from=blood /out/operalibre-server /app/
COPY --from=blood /out/web /app/web
