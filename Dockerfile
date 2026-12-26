FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked

FROM debian:bookworm-slim
COPY --from=build /src/target/release/arbol /usr/local/bin/arbol
RUN useradd --system arbol && mkdir -p /data && chown arbol /data
USER arbol
ENV BIND_ADDR=0.0.0.0:8080 UPLOAD_DIR=/data
EXPOSE 8080
CMD ["arbol"]
