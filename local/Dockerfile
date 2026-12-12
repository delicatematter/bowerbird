# syntax=docker/dockerfile:1
# Local Compose builds only; why: docs/architecture/build.md.

FROM node:lts-alpine AS ui
WORKDIR /src/ui
COPY ui/package.json ui/pnpm-lock.yaml ./
RUN npm install -g --silent "$(node -p "require('./package.json').packageManager")" \
    && pnpm install --frozen-lockfile
COPY assets /src/assets
COPY ui ./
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
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release -p bowerbird \
    && mkdir /out && cp target/release/bowerbird /out/

FROM scratch
COPY --from=build /out/bowerbird /bowerbird
USER 65534:65534
ENV BOWERBIRD_SERVE__LISTEN=0.0.0.0:7979 BOWERBIRD_PATHS__DATA_DIR=/data
ENTRYPOINT ["/bowerbird"]
CMD ["serve"]
