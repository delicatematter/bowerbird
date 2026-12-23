# syntax=docker/dockerfile:1
# The relay's static binary, license texts and TLS roots for `release.sh laptop`, which assembles
# the images from them. From the repository root:
#   docker build --platform linux/amd64 -f deploy/relay/Dockerfile --output type=local,dest=<dir> .
FROM rust:alpine AS build
# From bash on, for third-party-notices.sh; BusyBox's cat has no -s.
RUN apk add --no-cache gcc musl-dev ca-certificates bash coreutils git jq
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup toolchain install
COPY . .
ARG BOWERBIRD_RELAY_BUILD
ARG BOWERBIRD_VERSION
RUN cargo build --locked --profile relay -p bowerbird-relay
RUN CARGO_BUILD_TARGET=x86_64-unknown-linux-musl .github/third-party-notices.sh bowerbird-relay >/THIRD-PARTY-NOTICES

FROM scratch
COPY --from=build /src/target/relay/bowerbird-relay /bowerbird-relay
COPY --from=build /THIRD-PARTY-NOTICES /THIRD-PARTY-NOTICES
COPY --from=build /etc/ssl/certs/ca-certificates.crt /ca-certificates.crt
