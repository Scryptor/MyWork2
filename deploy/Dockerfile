FROM node:24-bookworm-slim AS ui
WORKDIR /src/apps/ui
COPY apps/ui/package*.json ./
RUN npm ci --no-audit --no-fund
COPY apps/ui ./
COPY crates/mw-api/bindings /src/crates/mw-api/bindings
COPY crates/mw-qr/src/icons/*.png /src/crates/mw-qr/src/icons/
RUN npm run build

FROM rust:1.95.0-bookworm AS server
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY apps/pc-diagnostics apps/pc-diagnostics
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release -p mw-server --bin mw-server \
    && cp target/release/mw-server /usr/local/bin/

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates postgresql-client-17 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 10001 --system --no-create-home --home-dir /var/lib/mywork mywork \
    && install -d -o mywork -m 0700 /var/lib/mywork
COPY --from=ui /src/apps/ui/build /opt/mywork/ui
COPY --from=server /usr/local/bin/mw-server /usr/local/bin/
COPY --chmod=755 deploy/start.sh /usr/local/bin/start.sh
ENV MW_DATA_DIR=/var/lib/mywork MW_UI_DIR=/opt/mywork/ui MW_LISTEN=0.0.0.0:8080
USER mywork
ENTRYPOINT ["/usr/local/bin/start.sh"]
CMD ["serve"]
