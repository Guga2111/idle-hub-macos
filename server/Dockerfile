# syntax=docker/dockerfile:1

# Imagens base fixadas por digest (tag legível + digest do índice multi-arquitetura).
FROM rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85 AS builder

WORKDIR /workspace/server

# Compila e coloca em cache apenas as dependências do Cargo.lock antes do código-fonte.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src \
    && printf 'pub fn _docker_dep_cache_stub() {}\n' > src/lib.rs \
    && printf 'fn main() {}\n' > src/main.rs \
    && cargo build --release --locked --bin idle-hub-server \
    && cargo clean --release -p idle-hub-server \
    && rm -rf src

# Copia migrations, assets estáticos (ambos embutidos no binário) e código-fonte real.
COPY migrations ./migrations
COPY assets ./assets
COPY src ./src

ARG IDLE_HUB_GIT_SHA=unknown
ENV IDLE_HUB_GIT_SHA=${IDLE_HUB_GIT_SHA}

RUN touch src/lib.rs src/main.rs \
    && cargo build --release --locked --bin idle-hub-server \
    && strip /workspace/server/target/release/idle-hub-server \
    && /workspace/server/target/release/idle-hub-server --version | grep -F "(${IDLE_HUB_GIT_SHA})"

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS runtime

ARG IDLE_HUB_GIT_SHA=unknown

LABEL org.opencontainers.image.title="idle-hub-server" \
      org.opencontainers.image.description="Serviço web do Idle Hub (Axum + PostgreSQL)" \
      org.opencontainers.image.revision="${IDLE_HUB_GIT_SHA}"

RUN groupadd --gid 10001 idlehub \
    && useradd --uid 10001 --gid 10001 --no-create-home --shell /usr/sbin/nologin idlehub

WORKDIR /app

COPY --from=builder --chown=10001:10001 /workspace/server/target/release/idle-hub-server /usr/local/bin/idle-hub-server
COPY --from=builder --chown=10001:10001 /workspace/server/migrations /app/migrations

ENV IDLE_HUB_BIND_ADDR=0.0.0.0:3000 \
    RUST_LOG=idle_hub_server=info,tower_http=info

USER 10001:10001

EXPOSE 3000

HEALTHCHECK --interval=10s --timeout=3s --start-period=20s --retries=6 \
    CMD ["/usr/local/bin/idle-hub-server", "--healthcheck"]

ENTRYPOINT ["/usr/local/bin/idle-hub-server"]
