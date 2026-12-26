# The Accordance server in Rust, with mediasoup's worker built in. Build from the
# workspace root: docker build -f docker/server.Dockerfile .
#
# Data is in /home/bun/.config/accordance. The server does not use Bun: the path is kept
# so existing volumes still work. Runs as UID 1000 (PUID/PGID change it), with HTTP on
# 4991 and WebRTC on 40000 (UDP and TCP). The Rust web client is served at /.

# the web client (WebAssembly) is the same for every architecture, so it builds once
# on the build machine
# trixie: the dx release binary needs glibc 2.39 or newer, which bookworm lacks
FROM --platform=$BUILDPLATFORM rust:1.100-trixie AS web

ARG DX_VERSION=0.7.10
ARG BUILDARCH
# the release tag, which the web app and the server report as their version
ARG ACCORDANCE_VERSION=
RUN set -eu; \
    case "$BUILDARCH" in \
        amd64) dx_arch=x86_64; dx_sha256=4363e4ed2a3f1eb7f4d38d2d59aed59ce43271c44c16b425e92c89a64761fbe7 ;; \
        arm64) dx_arch=aarch64; dx_sha256=8f1a17d3218700ffbe15e6540d936a178b2556fc801121a31082e3ba4ab9ef55 ;; \
        *) echo "Unsupported Dioxus CLI build architecture: $BUILDARCH" >&2; exit 1 ;; \
    esac; \
    rustup target add wasm32-unknown-unknown \
    && curl --fail --silent --show-error --location --retry 3 \
        "https://github.com/DioxusLabs/dioxus/releases/download/v${DX_VERSION}/dx-${dx_arch}-unknown-linux-gnu.tar.gz" \
        --output /tmp/dx.tar.gz \
    && printf '%s  %s\n' "$dx_sha256" /tmp/dx.tar.gz | sha256sum --check \
    && tar -xzf /tmp/dx.tar.gz -C /usr/local/bin dx \
    && rm /tmp/dx.tar.gz

WORKDIR /src
COPY . .
# Cargo's extraction locks are outside the registry mount. Keep parallel
# stages isolated and lock each cache against other builds of that stage.
RUN --mount=type=cache,id=accordance-web-registry-${BUILDARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=accordance-web-target-${BUILDARCH},target=/src/target,sharing=locked \
    rm -rf /src/target/dx/accordance/release/web/public \
    && cd crates/app \
    && cargo fetch --locked \
    && dx build --locked --release --platform web \
    && cp -r /src/target/dx/accordance/release/web/public /web

FROM rust:1.100-bookworm AS build

ARG TARGETARCH
ARG ACCORDANCE_VERSION=

# mediasoup-sys installs its build tools (invoke, meson, ninja) with pip, which wants a
# Python of its own, and formats the code it generates with rustfmt
RUN apt-get update \
    && apt-get install -y --no-install-recommends python3-venv python3-pip \
    && rm -rf /var/lib/apt/lists/* \
    && python3 -m venv /opt/mediasoup-python \
    && rustup component add rustfmt
ENV PYTHON=/opt/mediasoup-python/bin/python

WORKDIR /src
COPY . .
RUN --mount=type=cache,id=accordance-server-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=accordance-server-target-${TARGETARCH},target=/src/target,sharing=locked \
    cargo build --locked --release -p server \
    && cp target/release/accordance-server /accordance-server
RUN rustc --edition=2024 tools/product-notices.rs -o /tmp/product-notices \
    && /tmp/product-notices > /rust.txt

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 1000 accordance \
    && useradd --uid 1000 --gid 1000 --home-dir /home/bun --create-home accordance \
    && mkdir -p /home/bun/.config/accordance \
    && chown -R accordance:accordance /home/bun

COPY --from=build /accordance-server /usr/local/bin/accordance-server
COPY --from=web /web /usr/local/share/accordance/web
COPY LICENSE NOTICE licenses/mediasoup.txt licenses/worker.txt /usr/local/share/accordance/licenses/
COPY --from=build /rust.txt /usr/local/share/accordance/licenses/rust.txt
COPY docker/entrypoint.sh /entrypoint.sh

ENV ACCORDANCE_DATA_PATH=/home/bun/.config/accordance
ENV ACCORDANCE_INTERFACE_PATH=/usr/local/share/accordance/web
WORKDIR /home/bun
EXPOSE 4991/tcp 40000/udp 40000/tcp
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s \
    CMD ["/usr/local/bin/accordance-server", "healthcheck"]

ENTRYPOINT ["/entrypoint.sh"]
