# The CI image, linux/amd64 and linux/arm64. ci-image.yml builds it.
# The base stays the runner image so Kubernetes container hooks can drive it.
ARG TARGETARCH
FROM ghcr.io/actions/actions-runner:2.339.1@sha256:c42d2486c3e48af611257202bf1616cceaa916d5b56d5a1c84a5a138d206e84f AS tools
USER root
RUN --mount=type=bind,target=/repo /repo/.github/ci-image/install.sh /repo
USER runner
# A server pod reports all the host's CPUs but may use only a few, and its memory is limited.
ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    CARGO_BUILD_JOBS=4 \
    PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

FROM tools AS tools-amd64
ENV CARGO_BUILD_TARGET=x86_64-unknown-linux-musl

# install.sh's cross tools, for the shipped x86_64 binaries.
FROM tools AS tools-arm64
ENV CARGO_BUILD_TARGET=aarch64-unknown-linux-musl \
    CC_aarch64_unknown_linux_musl=musl-gcc \
    CC_x86_64_unknown_linux_musl=x86_64-musl-cc \
    AR_x86_64_unknown_linux_musl=x86_64-musl-ar \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=x86_64-musl-clang \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C link-self-contained=yes"

FROM tools-${TARGETARCH}
ARG CI_IMAGE_TAG
ENV CI_IMAGE_TAG=${CI_IMAGE_TAG}
