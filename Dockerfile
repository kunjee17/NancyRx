# syntax=docker/dockerfile:1
FROM rust:1-bookworm AS build
ARG BUILD_JOBS=1
ENV CARGO_BUILD_JOBS=${BUILD_JOBS} CMAKE_BUILD_PARALLEL_LEVEL=${BUILD_JOBS}
RUN apt-get update && apt-get install -y --no-install-recommends cmake pkg-config && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY . .
RUN cargo build --locked --release --all-features --example hosted_app

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=build /build/target/release/examples/hosted_app /usr/local/bin/nancyrx-host
USER 10001:10001
WORKDIR /app
ENV NANCY_BIND=0.0.0.0:3000
EXPOSE 3000
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/nancyrx-host"]
