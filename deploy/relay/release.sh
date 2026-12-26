#!/usr/bin/env bash
# The hosted relay's images and deploy (crates/bowerbird-relay/README.md, "Release and deploy").
#
#   release.sh id                         the Relay build: a hash of what the relay is made of
#   release.sh published                  the hosted image's digest if this build is on GHCR, else nothing
#   release.sh main                       points GHCR's :main at this build, already published
#   release.sh publish <dir>              assembles both images from <dir>'s bowerbird-relay,
#                                         THIRD-PARTY-NOTICES and ca-certificates.crt and pushes
#                                         them; prints the digest
#   release.sh deploy <digest> [flags]    wrangler deploy, unless the relay already serves this build
#   release.sh laptop [flags]             the binary from the Dockerfile, then publish and deploy
#
# Flags go to `wrangler deploy`. Cloudflare's registry and wrangler need CLOUDFLARE_API_TOKEN and
# CLOUDFLARE_ACCOUNT_ID; GHCR is pushed only with GHCR_TOKEN (CI).
# A Mac's bash 3.2 has no inherit_errexit: only build_id and version.sh run inside $(...), and
# each status is its last pipeline's.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd -P)
root=$(cd "$here/../.." && pwd -P)
GHCR=ghcr.io/delicatematter/bowerbird-relay
# Cloudflare's registry, namespaced by the account wrangler names.
CLOUDFLARE=registry.cloudflare.com
REPOSITORY=bowerbird-relay
# wrangler.jsonc's D1 database of agents' reports.
DATABASE=bowerbird-feedback
RELAY_ADDRESS=https://relay.bowerbird.sh
# Fixed, as in image.yml: the registry the images are assembled in lives only for this run.
LOCAL=127.0.0.1:55000
# A deploy rolls the container on its next miss.
DEPLOY_WAIT_SECS=600

fail() { echo "release.sh: $*" >&2; exit 1; }

# The one rule for "changed": every tracked file of the workspace crates the relay links (not its
# dev-dependencies) but their integration tests and docs, the workspace manifest and lock file,
# the toolchain, deploy/relay/ (images, Worker, this script), the license scripts and the
# workflow. `cargo metadata --no-deps` reads manifests only, so this needs no network.
build_id() {
  local crates
  crates=$(cd "$root" && cargo metadata --no-deps --format-version 1 | jq -r --arg root "$root/" '
    (.packages | map({key: .name, value: .}) | from_entries) as $by
    | def links($name): [$by[$name].dependencies[]
        | select(.path != null and (.kind == null or .kind == "build")) | .name];
      def closure: . as $seen | ([.[] | links(.)[]] | unique) - $seen
        | if . == [] then $seen else $seen + . | closure end;
      ["bowerbird-relay"] | closure | .[] | $by[.].manifest_path | ltrimstr($root) | rtrimstr("/Cargo.toml")')
  [ -n "$crates" ] || fail "cargo metadata named no crate"
  # shellcheck disable=SC2086 # one path per line, none with spaces
  (cd "$root" && git ls-files -z -- $crates Cargo.toml Cargo.lock rust-toolchain.toml deploy/relay \
      .github/linked-packages.sh .github/third-party-notices.sh .github/workflows/relay.yml \
      ':(exclude,glob)crates/*/tests/**' ':(exclude,glob)**/*.md' \
      | xargs -0 sha256sum | sha256sum | cut -c1-16)
}

# Registry sign-ins live and die with this run, never in ~/.docker.
work=$(mktemp -d)
registry_pid=
cleanup() {
  [ -z "$registry_pid" ] || kill "$registry_pid" 2>/dev/null || true
  rm -rf "$work" "$here/wrangler.deploy.jsonc"
}
trap cleanup EXIT
trap "exit 1" INT TERM
export DOCKER_CONFIG="$work/docker"

ghcr_login() {
  [ -n "${GHCR_TOKEN:-}" ] || return 1
  printf '%s' "$GHCR_TOKEN" | crane auth login ghcr.io -u "${GITHUB_ACTOR:-x}" --password-stdin >&2
}

# Outside deploy/relay, so wrangler reads no config: wrangler.jsonc refuses to load until deploy
# fills in its image.
wrangler() { (cd "$work" && "$here/node_modules/.bin/wrangler" "$@"); }

cloudflare_login() {
  [ -n "${CLOUDFLARE_ACCOUNT_ID:-}" ] || fail "CLOUDFLARE_ACCOUNT_ID is not set"
  local user
  # jq's errors quote their input, which is a password here.
  wrangler containers registries credentials --push --pull --json >"$work/credentials"
  user=$(jq -r '.username' "$work/credentials" 2>/dev/null) || fail "unreadable registry credentials"
  jq -r '.password' "$work/credentials" 2>/dev/null \
    | crane auth login "$CLOUDFLARE" -u "$user" --password-stdin >&2
  rm "$work/credentials"
}

# Any failure to read reads as not published: a broken sign-in then fails loudly at the push.
published() {
  local id
  id=$(build_id)
  ghcr_login || fail "GHCR_TOKEN is not set"
  crane digest "$GHCR:$id-cloudflare" || echo "$GHCR:$id-cloudflare is not published" >&2
}

point_main() {
  local id
  id=$(build_id)
  ghcr_login || fail "GHCR_TOKEN is not set"
  crane tag "$GHCR:$id" main >&2
}

# layer <tar> <uid> <path...>: appends paths under $work/root, owned by uid. COPYFILE_DISABLE and
# --no-xattrs keep a Mac's metadata out.
layer() {
  local tar=$1 uid=$2
  shift 2
  COPYFILE_DISABLE=1 tar --no-xattrs --owner="$uid" --group="$uid" --numeric-owner \
    -rf "$tar" -C "$work/root" "$@"
}

# Sets DIGEST, the hosted image's.
publish() {
  local dir=$1 id rootfs build
  id=$(build_id)
  [ -x "$dir/bowerbird-relay" ] && [ -s "$dir/THIRD-PARTY-NOTICES" ] && [ -f "$dir/ca-certificates.crt" ] \
    || fail "$dir lacks bowerbird-relay, THIRD-PARTY-NOTICES or ca-certificates.crt"
  rootfs="$work/root"
  mkdir -p "$rootfs/etc/ssl/certs" "$rootfs/config" "$rootfs/cache" "$rootfs/secrets"
  install -m 0755 "$dir/bowerbird-relay" "$rootfs/bowerbird-relay"
  install -m 0644 "$dir/THIRD-PARTY-NOTICES" "$rootfs/THIRD-PARTY-NOTICES"
  # rustls reads the system's roots; an empty image has none.
  install -m 0644 "$dir/ca-certificates.crt" "$rootfs/etc/ssl/certs/ca-certificates.crt"
  install -m 0644 "$here/cloudflare.toml" "$rootfs/config/relay.toml"
  chmod 0700 "$rootfs/cache" "$rootfs/secrets"

  crane registry serve --address "$LOCAL" 2>"$work/registry.log" &
  registry_pid=$!
  disown
  curl -fs --retry 20 --retry-connrefused --retry-delay 1 "http://$LOCAL/v2/" >/dev/null
  build="$LOCAL/relay"

  # Self-hosting: FROM scratch, config and keys mounted (compose.yaml).
  layer "$work/server.tar" 0 bowerbird-relay THIRD-PARTY-NOTICES etc
  layer "$work/server.tar" 65534 cache
  crane append --oci-empty-base -f "$work/server.tar" -t "$build:server-layer" >&2
  crane mutate "$build:server-layer" -t "$build:server" \
    --set-platform linux/amd64 \
    --entrypoint /bowerbird-relay,/config/relay.toml \
    --user 65534:65534 \
    -l org.opencontainers.image.source=https://github.com/delicatematter/bowerbird \
    -l org.opencontainers.image.licenses=MIT >&2

  # Cloudflare: FROM scratch too, with its config; `hosted` turns the keys it is handed into files.
  layer "$work/cloudflare.tar" 0 bowerbird-relay THIRD-PARTY-NOTICES etc config
  layer "$work/cloudflare.tar" 65534 cache secrets
  crane append --oci-empty-base -f "$work/cloudflare.tar" -t "$build:cloudflare-layer" >&2
  crane mutate "$build:cloudflare-layer" -t "$build:cloudflare" \
    --set-platform linux/amd64 \
    --entrypoint /bowerbird-relay,hosted,/config/relay.toml \
    --user 65534:65534 \
    -l org.opencontainers.image.source=https://github.com/delicatematter/bowerbird \
    -l org.opencontainers.image.licenses=MIT >&2
  DIGEST=$(crane digest "$build:cloudflare")

  cloudflare_login
  crane copy "$build:cloudflare" "$CLOUDFLARE/$CLOUDFLARE_ACCOUNT_ID/$REPOSITORY:$id" >&2
  if ghcr_login; then
    crane copy "$build:server" "$GHCR:$id" >&2
    crane tag "$GHCR:$id" main >&2
    # Last: `published` reads this tag as "built".
    crane copy "$build:cloudflare" "$GHCR:$id-cloudflare" >&2
  fi
  echo "Relay build $id: $REPOSITORY@$DIGEST" >&2
}

# Sets DATABASE_ID; the first deploy makes the database.
find_database() {
  wrangler d1 list --json >"$work/databases" || fail "wrangler d1 list failed: the API token needs D1: Edit"
  DATABASE_ID=$(jq -r --arg name "$DATABASE" '.[] | select(.name == $name) | .uuid' "$work/databases")
}

served_build() {
  curl -fsS --max-time 30 "$RELAY_ADDRESS/about" 2>/dev/null | jq -r '.build // empty' 2>/dev/null || true
}

deploy() {
  local digest=$1 id config waited=0
  shift
  [[ $digest =~ ^sha256:[0-9a-f]{64}$ ]] || fail "not a digest: $digest"
  id=$(build_id)
  if [ "$(served_build)" = "$id" ]; then
    echo "$RELAY_ADDRESS already serves build $id: no deploy" >&2
    return
  fi
  [ -n "${CLOUDFLARE_ACCOUNT_ID:-}" ] || fail "CLOUDFLARE_ACCOUNT_ID is not set"
  config="$here/wrangler.deploy.jsonc"
  find_database
  if [ -z "$DATABASE_ID" ]; then
    wrangler d1 create "$DATABASE" </dev/null >&2
    find_database
  fi
  sed -e "s|$CLOUDFLARE/<account-id>/$REPOSITORY@sha256:<digest>|$CLOUDFLARE/$CLOUDFLARE_ACCOUNT_ID/$REPOSITORY@$digest|" \
    -e "s|<database-id>|$DATABASE_ID|" \
    "$here/wrangler.jsonc" >"$config"
  grep -q "@$digest\"" "$config" || fail "wrangler.jsonc has no image line to fill in"
  grep -Eq '"database_id": "[0-9a-f-]{36}"' "$config" || fail "wrangler.jsonc has no database id to fill in"
  # Before the Worker that needs them.
  (cd "$here" && node_modules/.bin/wrangler d1 migrations apply "$DATABASE" --remote --config wrangler.deploy.jsonc)
  (cd "$here" && node_modules/.bin/wrangler deploy --config wrangler.deploy.jsonc "$@")
  until [ "$(served_build)" = "$id" ]; do
    [ "$waited" -lt "$DEPLOY_WAIT_SECS" ] || fail "$RELAY_ADDRESS/about does not name build $id after ${DEPLOY_WAIT_SECS}s"
    sleep 10
    waited=$((waited + 10))
  done
  echo "$RELAY_ADDRESS serves build $id" >&2
}

laptop() {
  local id version out
  id=$(build_id)
  version=$("$root/.github/version.sh")
  out="$work/binary"
  docker build --platform linux/amd64 -f "$here/Dockerfile" --build-arg BOWERBIRD_RELAY_BUILD="$id" \
    --build-arg BOWERBIRD_VERSION="$version" \
    --output "type=local,dest=$out" "$root" >&2
  publish "$out"
  deploy "$DIGEST" "$@"
}

command=${1:-}
shift || true
case $command in
  id) build_id ;;
  published) published ;;
  main) point_main ;;
  publish)
    [ $# -eq 1 ] || fail "usage: release.sh publish <dir>"
    publish "$1"
    echo "$DIGEST"
    ;;
  deploy)
    [ $# -ge 1 ] || fail "usage: release.sh deploy <digest> [flags]"
    deploy "$@"
    ;;
  laptop) laptop "$@" ;;
  *) fail "usage: release.sh id | published | main | publish <dir> | deploy <digest> [flags] | laptop [flags]" ;;
esac
