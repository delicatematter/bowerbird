# syntax=docker/dockerfile:1
# Local Compose builds only; why: docs/architecture/build.md.

FROM node:lts-alpine AS ui
WORKDIR /src/ui
COPY ui/package.json ui/pnpm-lock.yaml ./
RUN npm install -g --silent "$(node -p "require('./package.json').packageManager")" \
    && pnpm install --frozen-lockfile
COPY assets /src/assets
COPY ui ./
COPY crates/bowerbird-files/src/process/track_kind_words.json /src/crates/bowerbird-files/src/process/track_kind_words.json
RUN pnpm build

FROM rust:alpine AS build
RUN apk add --no-cache gcc musl-dev
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup toolchain install
COPY . .
COPY --from=ui /src/ui/dist ui/dist
ENV BOWERBIRD_UI_REQUIRED=1
# The context has no .git; compose passes the commit in.
ARG BOWERBIRD_COMMIT=unknown
ENV BOWERBIRD_COMMIT=$BOWERBIRD_COMMIT
# One target per compose project: cargo trusts another tree's newer artifacts.
ARG TARGET_CACHE
# The registry is shared. CARGO_HOME inside the mount puts cargo's package lock
# there too, so concurrent builds take turns only while downloading.
RUN --mount=type=cache,id=bowerbird-cargo-home,target=/cargo \
    --mount=type=cache,id=$TARGET_CACHE,target=/src/target \
    CARGO_HOME=/cargo cargo build --locked --release -p bowerbird \
    && mkdir /out && cp target/release/bowerbird /out/
RUN mkdir -m 700 -p /folders/state /folders/secrets /folders/cache /folders/key

FROM scratch
COPY --from=build /out/bowerbird /bowerbird
COPY --from=build --chown=65534:65534 /folders/ /
USER 65534:65534
ENV BOWERBIRD_SERVE__LISTEN=0.0.0.0:7979
VOLUME ["/state", "/secrets", "/cache", "/key"]
ENTRYPOINT ["/bowerbird"]
