# syntax=docker/dockerfile:1
# 猫爪远程信令服务镜像（只承载信令，不承载音视频）
FROM rust:1-bookworm AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY server ./server
RUN cargo build --locked --release -p mz-signaling

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin mz

COPY --from=builder /src/target/release/mz-signaling /usr/local/bin/mz-signaling

USER 10001:10001
ENV SIGNAL_BIND=0.0.0.0:8080 \
    RUST_LOG=info

EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8080/healthz >/dev/null || exit 1

ENTRYPOINT ["/usr/local/bin/mz-signaling"]
