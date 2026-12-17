# syntax=docker/dockerfile:1
# From the repository root: docker build -f deploy/relay/Dockerfile .
FROM rust:alpine AS build
RUN apk add --no-cache gcc musl-dev ca-certificates
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup toolchain install
COPY . .
RUN cargo build --locked --profile relay -p bowerbird-relay \
    && mkdir -p /out/cache \
    && cp target/relay/bowerbird-relay /out/

FROM scratch
COPY --from=build /out/bowerbird-relay /bowerbird-relay
# rustls reads the system's roots; scratch has none.
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build --chown=65534:65534 /out/cache /cache
USER 65534:65534
VOLUME ["/cache"]
ENTRYPOINT ["/bowerbird-relay", "/config/relay.toml"]
