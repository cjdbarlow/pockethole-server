FROM rust:1-slim-trixie AS build
WORKDIR /build
COPY src /build/src
COPY Cargo.toml Cargo.lock /build/
RUN cargo build --release --locked

FROM debian:trixie-slim
COPY --from=build /build/target/release/pockethole-server /usr/local/bin/
ENV POCKETHOLE_LISTEN=0.0.0.0:9090
ENV POCKETHOLE_DATA=/data
CMD ["pockethole-server", "start"]