FROM rust:1-bookworm AS build
WORKDIR /workspace
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY src-tauri/ src-tauri/
RUN cargo build --locked --release -p polar-index --features server --bin polar-index

FROM debian:bookworm-slim
COPY --from=build /workspace/target/release/polar-index /usr/local/bin/polar-index
COPY LICENSE /usr/share/doc/polar-index/LICENSE
ENV POLAR_CATALOG_FILE=/catalog/titles.jsonl POLAR_BIND=0.0.0.0 PORT=7000
USER 65532:65532
EXPOSE 7000
ENTRYPOINT ["/usr/local/bin/polar-index"]
