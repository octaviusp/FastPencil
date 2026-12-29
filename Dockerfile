# The FastPencil server and the page it serves: https://github.com/octaviusp/FastPencil#online
FROM rust:1.98.1-alpine AS build
RUN apk add --no-cache musl-dev gcc make bash && rustup target add wasm32-unknown-unknown
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/build \
    export CARGO_TARGET_DIR=/build && cargo build --release --locked -p fastpencil-server \
    && cp /build/release/fastpencil-server / && crates/web/build.sh && cp -r crates/web/dist /web

FROM alpine:3.23
RUN adduser -D -u 10001 fastpencil && mkdir /data && chown fastpencil /data
COPY --from=build /fastpencil-server /usr/local/bin/
COPY --from=build /web /web
COPY LICENSE /
USER fastpencil
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=6s --start-period=5s CMD ["fastpencil-server", "health"]
CMD ["fastpencil-server"]
