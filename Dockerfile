# Mirage health server (T011).
# Builder and runtime are both Debian 13 so the glibc versions match.
# Debian 12 mainstream support ended in June 2026; debian13 is the current base.
# The runtime image has no shell. HEALTHCHECK runs `mirage healthcheck`.
# Digests checked on 2026-12-14. rust-toolchain.toml pins the same compiler
# and is intentionally not copied: a copied file would make rustup download
# a second toolchain when the pin drifts.

FROM rust:1.100.1-trixie@sha256:df62ac7989cb1de3fe91497ed50fdb5148534baafcb75bdabef0a5f7b965f7a2 AS build

WORKDIR /src
ENV CARGO_TERM_COLOR=never

RUN rustc --version | grep -F '1.100.1'

COPY Cargo.toml Cargo.lock ./
COPY crates/mirage-core/Cargo.toml crates/mirage-core/Cargo.toml
COPY crates/mirage-adapter-mcp/Cargo.toml crates/mirage-adapter-mcp/Cargo.toml
COPY crates/mirage-adapter-telemetry/Cargo.toml crates/mirage-adapter-telemetry/Cargo.toml
COPY crates/mirage-adapter-sqlite/Cargo.toml crates/mirage-adapter-sqlite/Cargo.toml
COPY crates/mirage-server/Cargo.toml crates/mirage-server/Cargo.toml

# Dummy sources so this layer compiles the dependency graph. The real sources
# replace them below; only the workspace crates are rebuilt.
RUN mkdir -p \
        crates/mirage-core/src \
        crates/mirage-adapter-mcp/src \
        crates/mirage-adapter-telemetry/src \
        crates/mirage-adapter-sqlite/src \
        crates/mirage-server/src \
    && printf 'pub fn anchor() {}\n' > crates/mirage-core/src/lib.rs \
    && printf 'pub fn anchor() {}\n' > crates/mirage-adapter-mcp/src/lib.rs \
    && printf 'pub fn anchor() {}\n' > crates/mirage-adapter-telemetry/src/lib.rs \
    && printf 'pub fn anchor() {}\n' > crates/mirage-adapter-sqlite/src/lib.rs \
    && printf 'fn main() {}\n' > crates/mirage-server/src/main.rs \
    && cargo build --release --locked --bin mirage

COPY crates ./crates

RUN find crates -name '*.rs' -exec touch {} + \
    && cargo build --release --locked --offline --bin mirage \
    && mkdir -p /export/bin /export/log \
    && cp target/release/mirage /export/bin/mirage \
    && printf '%s\n' 'Mirage log directory. The process runs as uid 65532. Session JSON lines are appended to sessions.jsonl when this directory is writable. The same lines are written to stdout.' > /export/log/README \
    && chown -R 65532:65532 /export

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd

COPY --from=build --chown=65532:65532 /export/bin/mirage /usr/local/bin/mirage
COPY --from=build --chown=65532:65532 /export/log /var/log/mirage
COPY --chown=65532:65532 LICENSE NOTICE /usr/share/doc/mirage/

USER 65532:65532
WORKDIR /
EXPOSE 8080/tcp
VOLUME ["/var/log/mirage"]
ENV MIRAGE_LISTEN=0.0.0.0:8080 \
    MIRAGE_LOG_LEVEL=info
STOPSIGNAL SIGTERM

LABEL org.opencontainers.image.title="mirage" \
      org.opencontainers.image.description="Defensive MCP honeypot" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.source="https://github.com/Leyukaka/mirage-mcp"

HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
    CMD ["/usr/local/bin/mirage", "healthcheck"]

ENTRYPOINT ["/usr/local/bin/mirage"]
CMD ["serve"]
