# Dokkan cloud image: web UI + Rust server in one container.
# PostgreSQL runs as a separate service (see deploy/docker-compose.yml).
FROM node:22-slim AS web
WORKDIR /build/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN NODE_OPTIONS=--max-old-space-size=512 npm run build

FROM rust:1-slim AS server
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY migrations/ migrations/
COPY docs/ docs/
# One job keeps the build inside small free/student VMs (1-2 GiB RAM + swap).
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    CARGO_BUILD_JOBS=1 cargo build --release -p dokkan-server \
 && cp target/release/dokkan-server /build/dokkan-server

FROM debian:bookworm-slim
# postgresql-client gives pg_dump/pg_restore for in-app backup.
RUN apt-get update \
 && apt-get install -y --no-install-recommends postgresql-client ca-certificates curl \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=server /build/dokkan-server /app/dokkan-server
COPY --from=web /build/web/dist /app/web
ENV BIND_ADDR=0.0.0.0:8080 \
    DOKKAN_WEB_DIR=/app/web \
    DOKKAN_HOME=/data
RUN mkdir -p /data/backups
VOLUME ["/data"]
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --retries=3 \
  CMD curl -fs http://127.0.0.1:8080/health || exit 1
CMD ["/app/dokkan-server"]
