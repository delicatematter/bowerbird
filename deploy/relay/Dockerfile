# syntax=docker/dockerfile:1
# The relay's static binary and TLS roots for `release.sh laptop`, which assembles the images
# from them. From the repository root:
#   docker build --platform linux/amd64 -f deploy/relay/Dockerfile --output type=local,dest=<dir> .
FROM rust:alpine AS build
RUN apk add --no-cache gcc musl-dev ca-certificates
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup toolchain install
COPY . .
ARG BOWERBIRD_RELAY_BUILD
ARG BOWERBIRD_VERSION
RUN cargo build --locked --profile relay -p bowerbird-relay

FROM scratch
COPY --from=build /src/target/relay/bowerbird-relay /bowerbird-relay
COPY --from=build /etc/ssl/certs/ca-certificates.crt /ca-certificates.crt
