#!/usr/bin/env bash
# Run as root by the Dockerfile, once per architecture: installs what the CI jobs need.
# Arg: repository root.
set -euo pipefail
repo=$1

NODE_VERSION=26.15.1
RUSTUP_VERSION=1.29.4
DENY_VERSION=0.22.3
# Assembles and pushes images without Docker (image.yml, release.sh).
CRANE_VERSION=v0.22.1
ZIG_VERSION=0.17.1
# Checks who built an image (release.sh).
GH_VERSION=v2.108.0
# Builds the deb and the rpm (packages.sh).
NFPM_VERSION=v2.49.2
# Docker's default seccomp profile, for image.yml's hardened-restart job.
SECCOMP_VERSION=v0.3.0
SECCOMP_SHA256=6416b47770785a41ac59073cdc77d9fe98517df2799dc83ef207e622de3053f6

arch=$(uname -m)
case $arch in
  x86_64)
    node_arch=x64 crane_arch=x86_64 nfpm_arch=x86_64 gh_arch=amd64
    NODE_SHA256=1866b4e5a0116e006cdffd40c32980429760613406df18fa5e8900efd0a662cd
    RUSTUP_SHA256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13
    DENY_SHA256=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c
    CRANE_SHA256=0ab7a1d6932a213aed964ce97666c3077fe691c8606413674a8b3e0b9ec4cda0
    NFPM_SHA256=494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15
    GH_SHA256=09e70fd99387e52be0194131aafbac111d3404970ccc0a936f77654bba5f691e
    ;;
  aarch64)
    node_arch=arm64 crane_arch=arm64 nfpm_arch=arm64 gh_arch=arm64
    NODE_SHA256=445cbe20f8dd106dabd470c81bcb0f7758684dac81dc2b68dffcb8af6de927b5
    RUSTUP_SHA256=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125
    DENY_SHA256=7058ed596d0c395c793f8b9da2a5f9c1701bcf80988bead0e3774b30fc15b68d
    CRANE_SHA256=898c0cff975f898a33e8c4580bdafb0e7c02c7faa33374e946762f97c4ab7110
    NFPM_SHA256=c8fbda66464c76d0dff238ac6edbca5d818c14b333a10611f7dd9a492b7cefde
    GH_SHA256=46bb1b078dc84ce817b6a14dc1eeb3e1d7c7e6c16f61a84b73ed8a2f4466df02
    ZIG_SHA256=a1546d5646eb184437918d6635ca6b762a0e889eac09cef720ee7a1ed3fe7795
    ;;
  *) echo "no tools pinned for $arch"; exit 1 ;;
esac

tmp=$(mktemp -d)
fetch() { # fetch <url> <sha256> <file>
  curl --proto '=https' --tlsv1.2 -fsSL --retry 3 -o "$3" "$1"
  echo "$2  $3" | sha256sum -c -
}

# gcc + libc6-dev: host build scripts and proc-macros link with `cc`.
# musl-tools: musl-gcc, which cc-rs uses for the native musl target's C code.
# uidmap: newuidmap, so rootless runc can map the image's user (hardened-restart.sh).
# rpm, createrepo-c: sign the rpm files and write the list that dnf reads (sign-packages.sh).
packages=(gcc libc6-dev musl-tools binutils file jq xz-utils uidmap createrepo-c rpm)
# clang, lld: link x86_64 binaries. qemu: runs one's --version.
[ "$arch" = x86_64 ] || packages+=(clang lld qemu-user-static)
apt-get update -qq
apt-get install -y -qq --no-install-recommends "${packages[@]}"
# Every job pulls this image: keep the one emulator image.yml runs.
find /usr/bin -name 'qemu-*-static' ! -name qemu-x86_64-static -delete
apt-get clean
rm -rf /var/lib/apt/lists/*
# A setuid newuidmap fails in a container without CAP_SYS_ADMIN; a file capability keeps the
# caller's uid, which owns the new user namespace.
chmod 0755 /usr/bin/newuidmap /usr/bin/newgidmap
setcap cap_setuid+ep /usr/bin/newuidmap
setcap cap_setgid+ep /usr/bin/newgidmap

# The public roots, for the relay's image: a runner may mount its own CA bundle over
# /etc/ssl/certs.
install -m 0644 /etc/ssl/certs/ca-certificates.crt /usr/local/share/public-roots.crt

fetch "https://nodejs.org/dist/v$NODE_VERSION/node-v$NODE_VERSION-linux-$node_arch.tar.gz" "$NODE_SHA256" "$tmp/node.tgz"
tar -xzf "$tmp/node.tgz" -C /usr/local --strip-components=1 --no-same-owner \
  --exclude CHANGELOG.md --exclude LICENSE --exclude README.md
npm install -g --silent "$(node -p "require('$repo/ui/package.json').packageManager")"
rm -rf /root/.npm

# Owned by the job user, so a PR that bumps rust-toolchain.toml can still install the new
# toolchain before the image is rebuilt.
export RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo
fetch "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init" "$RUSTUP_SHA256" "$tmp/rustup-init"
chmod +x "$tmp/rustup-init"
"$tmp/rustup-init" -y -q --no-modify-path --profile minimal --default-toolchain none
# rust-toolchain.toml adds x86_64-unknown-linux-musl.
(cd "$repo" && "$CARGO_HOME/bin/rustup" toolchain install \
  && "$CARGO_HOME/bin/rustup" target add "$arch-unknown-linux-musl")
"$CARGO_HOME/bin/rustup" default "$(sed -n 's/^channel = "\(.*\)"/\1/p' "$repo/rust-toolchain.toml")"
rm -rf "${RUSTUP_HOME:?}/downloads" "${RUSTUP_HOME:?}/tmp"

fetch "https://github.com/EmbarkStudios/cargo-deny/releases/download/$DENY_VERSION/cargo-deny-$DENY_VERSION-$arch-unknown-linux-musl.tar.gz" "$DENY_SHA256" "$tmp/deny.tgz"
tar -xzf "$tmp/deny.tgz" -C "$CARGO_HOME/bin" --strip-components=1 --no-same-owner \
  "cargo-deny-$DENY_VERSION-$arch-unknown-linux-musl/cargo-deny"

fetch "https://github.com/google/go-containerregistry/releases/download/$CRANE_VERSION/go-containerregistry_Linux_$crane_arch.tar.gz" "$CRANE_SHA256" "$tmp/crane.tgz"
tar -xzf "$tmp/crane.tgz" -C /usr/local/bin --no-same-owner crane

fetch "https://github.com/goreleaser/nfpm/releases/download/$NFPM_VERSION/nfpm_${NFPM_VERSION#v}_Linux_$nfpm_arch.tar.gz" "$NFPM_SHA256" "$tmp/nfpm.tgz"
tar -xzf "$tmp/nfpm.tgz" -C /usr/local/bin --no-same-owner nfpm

fetch "https://github.com/cli/cli/releases/download/$GH_VERSION/gh_${GH_VERSION#v}_linux_$gh_arch.tar.gz" "$GH_SHA256" "$tmp/gh.tgz"
tar -xzf "$tmp/gh.tgz" -C /usr/local/bin --strip-components=2 --no-same-owner "gh_${GH_VERSION#v}_linux_$gh_arch/bin/gh"

mkdir -p /usr/local/share/seccomp
fetch "https://raw.githubusercontent.com/moby/profiles/seccomp/$SECCOMP_VERSION/seccomp/default.json" "$SECCOMP_SHA256" /usr/local/share/seccomp/default.json

# For x86_64-unknown-linux-musl on arm64, zig compiles the C deps (it carries musl headers for
# every arch) and clang with lld links against Rust's own musl, as gcc does on x86_64: the
# binary stays static-pie. zig as the linker makes it non-PIE. The Dockerfile names these.
if [ "$arch" != x86_64 ]; then
  mkdir -p /usr/local/zig
  fetch "https://ziglang.org/download/$ZIG_VERSION/zig-$arch-linux-$ZIG_VERSION.tar.xz" "$ZIG_SHA256" "$tmp/zig.txz"
  tar -xJf "$tmp/zig.txz" -C /usr/local/zig --strip-components=1 --no-same-owner
  # Other systems' C headers, a third of it.
  rm -r /usr/local/zig/lib/libc/mingw /usr/local/zig/lib/libc/include/{any-windows-any,any-darwin-any,*bsd*}
  ln -s /usr/local/zig/zig /usr/local/bin/zig
  # cc-rs passes clang's --target=, which zig cc does not parse. zig cc turns on UBSan, whose
  # runtime Rust's musl link lacks.
  cat >/usr/local/bin/x86_64-musl-cc <<'SH'
#!/usr/bin/env bash
args=()
for a in "$@"; do [[ $a == --target=* ]] || args+=("$a"); done
exec zig cc -target x86_64-linux-musl -fno-sanitize=undefined "${args[@]}"
SH
  printf '#!/bin/sh\nexec zig ar "$@"\n' >/usr/local/bin/x86_64-musl-ar
  printf '#!/bin/sh\nexec clang --target=x86_64-unknown-linux-musl -fuse-ld=lld "$@"\n' >/usr/local/bin/x86_64-musl-clang
  chmod 0755 /usr/local/bin/x86_64-musl-*
fi

chown -R runner:runner "$RUSTUP_HOME" "$CARGO_HOME"
rm -rf "$tmp"
