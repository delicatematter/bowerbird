# syntax=docker/dockerfile:1
# From the repository root: docker build -f deploy/relay/Dockerfile .
# The hosted relay on Cloudflare builds with --build-arg HOST=cloudflare (wrangler.jsonc).
ARG HOST=server

FROM rust:alpine AS build
RUN apk add --no-cache gcc musl-dev ca-certificates
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup toolchain install
COPY . .
RUN cargo build --locked --profile relay -p bowerbird-relay \
    && mkdir -p /out/cache /out/secrets \
    && cp target/relay/bowerbird-relay /out/

FROM scratch AS server
COPY --from=build /out/bowerbird-relay /bowerbird-relay
# rustls reads the system's roots; scratch has none.
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build --chown=65534:65534 /out/cache /cache
USER 65534:65534
VOLUME ["/cache"]
ENTRYPOINT ["/bowerbird-relay", "/config/relay.toml"]

# Cloudflare hands the keys over only as environment variables, so a shell writes them to the
# files the relay reads. Mounts do not exist there, so the config is in the image.
FROM busybox:musl AS cloudflare
COPY --from=build /out/bowerbird-relay /bowerbird-relay
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build --chown=65534:65534 /out/cache /cache
COPY --from=build --chown=65534:65534 /out/secrets /secrets
COPY deploy/relay/cloudflare.toml /config/relay.toml
COPY deploy/relay/start.sh /start.sh
USER 65534:65534
ENTRYPOINT ["/start.sh"]

FROM ${HOST}
