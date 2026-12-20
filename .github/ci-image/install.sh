#!/usr/bin/env bash
# Run as root in the base image: installs what the ci job needs. ci-image.yml captures every
# file this adds as one layer, so nothing may be written outside the image's filesystem.
# Arg: repository root.
set -euo pipefail
repo=$1

NODE_VERSION=26.15.1
NODE_SHA256=1866b4e5a0116e006cdffd40c32980429760613406df18fa5e8900efd0a662cd
RUSTUP_VERSION=1.29.4
RUSTUP_SHA256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13
DENY_VERSION=0.22.3
DENY_SHA256=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c
MACHETE_VERSION=v0.10.1
MACHETE_SHA256=785d381985140ffa172246d82089adeb7f2eb9c774d961c48f77a4494023afb5
# Assembles and pushes images without Docker (image.yml, ci-image.yml).
CRANE_VERSION=v0.22.1
CRANE_SHA256=0ab7a1d6932a213aed964ce97666c3077fe691c8606413674a8b3e0b9ec4cda0
# Docker's default seccomp profile, for image.yml's hardened-restart job.
SECCOMP_VERSION=v0.3.0
SECCOMP_SHA256=6416b47770785a41ac59073cdc77d9fe98517df2799dc83ef207e622de3053f6

tmp=$(mktemp -d)
fetch() { # fetch <url> <sha256> <file>
  curl --proto '=https' --tlsv1.2 -fsSL -o "$3" "$1"
  echo "$2  $3" | sha256sum -c -
}

# gcc + libc6-dev: host build scripts and proc-macros link with `cc`.
# musl-tools: musl-gcc, which cc-rs uses for the musl target's C code.
# uidmap: newuidmap, so rootless runc can map the image's user (hardened-restart.sh).
apt-get update -qq
apt-get install -y -qq --no-install-recommends gcc libc6-dev musl-tools file uidmap
apt-get clean
rm -rf /var/lib/apt/lists/*
# A setuid newuidmap fails in a pod without CAP_SYS_ADMIN; a file capability keeps the
# caller's uid, which owns the new user namespace.
chmod 0755 /usr/bin/newuidmap /usr/bin/newgidmap
setcap cap_setuid+ep /usr/bin/newuidmap
setcap cap_setgid+ep /usr/bin/newgidmap

fetch "https://nodejs.org/dist/v$NODE_VERSION/node-v$NODE_VERSION-linux-x64.tar.gz" "$NODE_SHA256" "$tmp/node.tgz"
tar -xzf "$tmp/node.tgz" -C /usr/local --strip-components=1 --no-same-owner \
  --exclude CHANGELOG.md --exclude LICENSE --exclude README.md
npm install -g --silent "$(node -p "require('$repo/ui/package.json').packageManager")"
rm -rf /root/.npm

# Owned by the job user, so a PR that bumps rust-toolchain.toml can still install the new
# toolchain before the image is rebuilt.
export RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo
fetch "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/x86_64-unknown-linux-gnu/rustup-init" "$RUSTUP_SHA256" "$tmp/rustup-init"
chmod +x "$tmp/rustup-init"
"$tmp/rustup-init" -y -q --no-modify-path --profile minimal --default-toolchain none
(cd "$repo" && "$CARGO_HOME/bin/rustup" toolchain install)
"$CARGO_HOME/bin/rustup" default "$(sed -n 's/^channel = "\(.*\)"/\1/p' "$repo/rust-toolchain.toml")"
rm -rf "$RUSTUP_HOME/downloads" "$RUSTUP_HOME/tmp"

fetch "https://github.com/EmbarkStudios/cargo-deny/releases/download/$DENY_VERSION/cargo-deny-$DENY_VERSION-x86_64-unknown-linux-musl.tar.gz" "$DENY_SHA256" "$tmp/deny.tgz"
tar -xzf "$tmp/deny.tgz" -C "$CARGO_HOME/bin" --strip-components=1 --no-same-owner \
  "cargo-deny-$DENY_VERSION-x86_64-unknown-linux-musl/cargo-deny"

fetch "https://github.com/bnjbvr/cargo-machete/releases/download/$MACHETE_VERSION/cargo-machete-$MACHETE_VERSION-x86_64-unknown-linux-musl.tar.gz" "$MACHETE_SHA256" "$tmp/machete.tgz"
tar -xzf "$tmp/machete.tgz" -C "$CARGO_HOME/bin" --strip-components=1 --no-same-owner \
  "cargo-machete-$MACHETE_VERSION-x86_64-unknown-linux-musl/cargo-machete"

fetch "https://github.com/google/go-containerregistry/releases/download/$CRANE_VERSION/go-containerregistry_Linux_x86_64.tar.gz" "$CRANE_SHA256" "$tmp/crane.tgz"
tar -xzf "$tmp/crane.tgz" -C /usr/local/bin --no-same-owner crane

mkdir -p /usr/local/share/seccomp
fetch "https://raw.githubusercontent.com/moby/profiles/seccomp/$SECCOMP_VERSION/seccomp/default.json" "$SECCOMP_SHA256" /usr/local/share/seccomp/default.json

chown -R runner:runner "$RUSTUP_HOME" "$CARGO_HOME"
rm -rf "$tmp"
