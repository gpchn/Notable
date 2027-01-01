FROM rust:1-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=build /app/target/release/notable-server /usr/local/bin/notable-server
ENV NOTABLE_BIND=0.0.0.0:8787
ENV NOTABLE_DATA_DIR=/data
VOLUME ["/data"]
EXPOSE 8787
CMD ["notable-server"]
