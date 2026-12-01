# The Accordance server in Rust, with mediasoup's worker built in. Build from the
# workspace root: docker build -f docker/server.Dockerfile .
#
# Drop-in for the reference image: the same data path (/home/bun/.config/accordance)
# and UID 1000, PUID/PGID remapping, ACCORDANCE_* configuration, HTTP on 4991 and
# WebRTC on 40000 (UDP and TCP).

FROM rust:1.100-bookworm AS build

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
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release -p server \
    && cp target/release/accordance-server /accordance-server

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 1000 accordance \
    && useradd --uid 1000 --gid 1000 --home-dir /home/bun --create-home accordance \
    && mkdir -p /home/bun/.config/accordance \
    && chown -R accordance:accordance /home/bun

COPY --from=build /accordance-server /usr/local/bin/accordance-server
COPY docker/entrypoint.sh /entrypoint.sh

ENV ACCORDANCE_DATA_PATH=/home/bun/.config/accordance
WORKDIR /home/bun
EXPOSE 4991/tcp 40000/udp 40000/tcp
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s \
    CMD ["/usr/local/bin/accordance-server", "healthcheck"]

ENTRYPOINT ["/entrypoint.sh"]
