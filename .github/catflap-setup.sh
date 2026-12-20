#!/usr/bin/env bash
# Usage: catflap-setup.sh <tool>...   tools: node rust lint cross crane qemu
# Installs on a cold Catflap VM (arm64, nothing kept between jobs) what the CI image gives
# the server's jobs, at the versions in .github/ci-image/install.sh.
#   rust: the pinned toolchain, plus musl-gcc for aarch64-unknown-linux-musl.
#   lint: cargo-deny, cargo-machete.
#   cross: for x86_64-unknown-linux-musl, zig compiles the C deps (it carries musl headers for
#     every arch) and clang with lld links against Rust's own musl, as gcc does on the server:
#     the binary stays static-pie. zig as the linker makes it non-PIE.
#   qemu: qemu-x86_64-static, to run an x86_64 binary's --version.
set -euo pipefail

NODE_VERSION=26.15.0
NODE_SHA256=7fee839b2ac4e5f1ed4cf56c2e484b317e9ca8e06b7829fa10ba465a98251e67
RUSTUP_VERSION=1.29.3
RUSTUP_SHA256=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282
DENY_VERSION=0.22.3
DENY_SHA256=7058ed596d0c395c793f8b9da2a5f9c1701bcf80988bead0e3774b30fc15b68d
MACHETE_VERSION=v0.10.1
MACHETE_SHA256=32271da65eee1b52af60aad7ed34c0466d05b58988fbaeadda510bcef5765282
CRANE_VERSION=v0.22.1
CRANE_SHA256=898c0cff975f898a33e8c4580bdafb0e7c02c7faa33374e946762f97c4ab7110
ZIG_VERSION=0.17.1
ZIG_SHA256=a1546d5646eb184437918d6635ca6b762a0e889eac09cef720ee7a1ed3fe7795

has() { local t; for t in "${tools[@]}"; do [ "$t" = "$1" ] && return 0; done; return 1; }
tools=("$@")
tmp=$(mktemp -d)
bin=$HOME/.local/bin
mkdir -p "$bin"
fetch() { # fetch <url> <sha256> <file>
  curl --proto '=https' --tlsv1.2 -fsSL --retry 3 -o "$3" "$1"
  echo "$2  $3" | sha256sum -c -
}

# A Catflap VM's /etc/hosts does not name localhost, and tests connect to it by name.
grep -qw localhost /etc/hosts || echo '127.0.0.1 localhost' | sudo tee -a /etc/hosts >/dev/null

packages=(file binutils jq xz-utils)
has rust && packages+=(gcc libc6-dev musl-tools)
has cross && packages+=(clang lld)
has qemu && packages+=(qemu-user-static)
sudo DEBIAN_FRONTEND=noninteractive apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends "${packages[@]}" >/dev/null

if has node; then
  node=$HOME/.local/node
  mkdir -p "$node"
  fetch "https://nodejs.org/dist/v$NODE_VERSION/node-v$NODE_VERSION-linux-arm64.tar.gz" "$NODE_SHA256" "$tmp/node.tgz"
  tar -xzf "$tmp/node.tgz" -C "$node" --strip-components=1
  PATH=$node/bin:$PATH npm install -g --silent "$(PATH=$node/bin:$PATH node -p "require('./ui/package.json').packageManager")"
  echo "$node/bin" >> "$GITHUB_PATH"
fi

if has rust; then
  export CARGO_HOME=$HOME/.cargo RUSTUP_HOME=$HOME/.rustup
  fetch "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/aarch64-unknown-linux-gnu/rustup-init" "$RUSTUP_SHA256" "$tmp/rustup-init"
  chmod +x "$tmp/rustup-init"
  "$tmp/rustup-init" -y -q --no-modify-path --profile minimal --default-toolchain none
  # rust-toolchain.toml adds x86_64-unknown-linux-musl.
  "$CARGO_HOME/bin/rustup" toolchain install
  "$CARGO_HOME/bin/rustup" target add aarch64-unknown-linux-musl
  echo "$CARGO_HOME/bin" >> "$GITHUB_PATH"
fi

if has lint; then
  fetch "https://github.com/EmbarkStudios/cargo-deny/releases/download/$DENY_VERSION/cargo-deny-$DENY_VERSION-aarch64-unknown-linux-musl.tar.gz" "$DENY_SHA256" "$tmp/deny.tgz"
  tar -xzf "$tmp/deny.tgz" -C "$bin" --strip-components=1 "cargo-deny-$DENY_VERSION-aarch64-unknown-linux-musl/cargo-deny"
  fetch "https://github.com/bnjbvr/cargo-machete/releases/download/$MACHETE_VERSION/cargo-machete-$MACHETE_VERSION-aarch64-unknown-linux-musl.tar.gz" "$MACHETE_SHA256" "$tmp/machete.tgz"
  tar -xzf "$tmp/machete.tgz" -C "$bin" --strip-components=1 "cargo-machete-$MACHETE_VERSION-aarch64-unknown-linux-musl/cargo-machete"
fi

if has cross; then
  zig=$HOME/.local/zig
  mkdir -p "$zig"
  fetch "https://ziglang.org/download/$ZIG_VERSION/zig-aarch64-linux-$ZIG_VERSION.tar.xz" "$ZIG_SHA256" "$tmp/zig.txz"
  tar -xJf "$tmp/zig.txz" -C "$zig" --strip-components=1
  ln -s "$zig/zig" "$bin/zig"
  # cc-rs passes clang's --target=, which zig cc does not parse. zig cc turns on UBSan, whose
  # runtime Rust's musl link lacks.
  cat >"$bin/x86_64-musl-cc" <<'SH'
#!/usr/bin/env bash
args=()
for a in "$@"; do [[ $a == --target=* ]] || args+=("$a"); done
exec zig cc -target x86_64-linux-musl -fno-sanitize=undefined "${args[@]}"
SH
  printf '#!/bin/sh\nexec zig ar "$@"\n' >"$bin/x86_64-musl-ar"
  printf '#!/bin/sh\nexec clang --target=x86_64-unknown-linux-musl -fuse-ld=lld "$@"\n' >"$bin/x86_64-musl-clang"
  chmod +x "$bin"/x86_64-musl-*
  {
    echo "CC_x86_64_unknown_linux_musl=$bin/x86_64-musl-cc"
    echo "AR_x86_64_unknown_linux_musl=$bin/x86_64-musl-ar"
    echo "CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=$bin/x86_64-musl-clang"
    echo "CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS=-C link-self-contained=yes"
  } >>"$GITHUB_ENV"
fi

if has crane; then
  fetch "https://github.com/google/go-containerregistry/releases/download/$CRANE_VERSION/go-containerregistry_Linux_arm64.tar.gz" "$CRANE_SHA256" "$tmp/crane.tgz"
  tar -xzf "$tmp/crane.tgz" -C "$bin" crane
fi

echo "$bin" >> "$GITHUB_PATH"
rm -rf "$tmp"
