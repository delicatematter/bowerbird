#!/usr/bin/env bash
# Usage: deploy/linux/test-installs.sh latest|local <folder> [system...]
# Runs the README's Linux steps, read from README.md itself, in Docker containers with systemd.
#   latest           installs what the steps give today
#   local <folder>   installs packages built from this tree. The folder has a Linux bowerbird for this
#                    machine's architecture and its THIRD-PARTY-NOTICES.
#   system           debian, ubuntu, fedora, alma9, alma10 or suse. Default: all
# Needs docker and jq. The containers are privileged, because systemd is. They run on the machine's own
# architecture alone: an emulator needs memory that is writable and executable, which the unit refuses.
#
# In local mode github.com and bowerbird.sh are a web server here, with a certificate the containers
# trust, so the steps run unchanged.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
usage() { sed -n '2,7s/^# //p' "$0" >&2; exit 2; }

mode=${1:-} built=
case $mode in
  latest) shift ;;
  local) [ -d "${2:-}" ] || usage; built=$(cd "$2" && pwd); shift 2 ;;
  *) usage ;;
esac
[ $# -gt 0 ] || set -- debian ubuntu fedora alma9 alma10 suse

name=bowerbird-installs-$$
work=$(mktemp -d)
cleanup() {
  docker ps -aq --filter "label=$name" | xargs docker rm -f >/dev/null 2>&1 || true
  docker network rm "$name" >/dev/null 2>&1 || true
  docker volume rm "$name" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM HUP
docker network create "$name" >/dev/null
: >"$work/results"

# --- The steps -------------------------------------------------------------------------------------

# The code under one heading of the README's Linux section. An ARM machine takes the arm64 files, as it says there.
steps() { # language, heading
  awk -v language="$1" -v heading="#### $2" '
    /^<summary>/ {linux = $0 == "<summary>Linux</summary>"}
    $0 == "</details>" {linux = on = 0}
    /^#### / {on = linux && $0 == heading; next}
    /^```/ {code = on && $0 == "```" language; next}
    code {print; found = 1}
    END {exit !found}' "$root/README.md" | sed "s/linux-amd64/linux-$arch/g"
}

# --- Packages from this tree -----------------------------------------------------------------------

newest() { # version
  docker exec -i "$name-web" sh -c 'cat >/etc/nginx/conf.d/default.conf && nginx -s reload 2>/dev/null && sleep 2' <<END
server {
  listen 443 ssl;
  ssl_certificate /srv/server.pem;
  ssl_certificate_key /srv/server.key;
  root /srv;
  location ~ ^/delicatematter/bowerbird/releases/latest/download/(.*)\$ { return 302 https://github.com/delicatematter/bowerbird/releases/download/v$1/\$1; }
  location /rpm/ { alias /srv/rpm-$1/; }
}
END
}

build() {
  local nfpm
  nfpm=$(sed -n 's/^NFPM_VERSION=//p' "$root/.github/ci-image/install.sh")
  docker build -q -t bowerbird-installs-tools - >/dev/null <<END
FROM ghcr.io/goreleaser/nfpm:$nfpm AS nfpm
FROM ubuntu:24.04
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends createrepo-c gpg gpg-agent openssl rpm
COPY --from=nfpm /usr/bin/nfpm /usr/local/bin/
END
  docker run --rm -i --label "$name" -e "ARCH=$arch" -v "$root:/tree:ro" -v "$built:/built:ro" -v "$name:/srv" bowerbird-installs-tools bash -euo pipefail >"$work/log" 2>&1 <<'END' || { cat "$work/log"; exit 1; }
mkdir -p /src/deploy
cp -r /tree/.github /tree/LICENSE /src/
cp -r /tree/deploy/linux /src/deploy/
cd /src
export GNUPGHOME=/root/gnupg
mkdir -m 700 "$GNUPGHOME"
{
  gpg --batch --passphrase '' --quick-generate-key Test rsa3072 cert never
  root=$(gpg --list-keys --with-colons | awk -F: '$1 == "fpr" {print $10; exit}')
  gpg --batch --passphrase '' --quick-add-key "$root" rsa3072 sign 2y
} 2>/dev/null
gpg --armor --export >deploy/linux/bowerbird.asc
key=$(gpg --armor --export-secret-subkeys)
for version in 1.0.1 1.0.2; do
  out=/srv/delicatematter/bowerbird/releases/download/v$version
  mkdir -p "$out" "/srv/rpm-$version"
  .github/packages.sh "$version" "$ARCH" /built "$out"
  PACKAGE_SIGNING_KEY=$key .github/sign-packages.sh "v$version" "$out"
  tar -xzf "$out/rpm-repodata.tar.gz" -C "/srv/rpm-$version" --no-same-owner
done

openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=Test -keyout ca.key -out /srv/ca.crt \
  -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign
openssl req -newkey rsa:2048 -nodes -subj /CN=github.com -keyout /srv/server.key -out server.csr
openssl x509 -req -in server.csr -CA /srv/ca.crt -CAkey ca.key -CAcreateserial -days 2 -out /srv/server.pem \
  -extfile <(echo subjectAltName=DNS:github.com,DNS:bowerbird.sh)
chmod -R a+rX /srv
END
  docker run -d --label "$name" --name "$name-web" --network "$name" --network-alias github.com --network-alias bowerbird.sh \
    -v "$name:/srv:ro" nginx:alpine >/dev/null
  docker cp -q "$name-web:/srv/ca.crt" "$work/ca.crt"
}

# --- One system ------------------------------------------------------------------------------------

machine() {
  local from setup
  local apt='apt-get update -qq && apt-get install -y -qq systemd systemd-sysv sudo curl ca-certificates unattended-upgrades && echo "APT::Get::Assume-Yes 1;" >/etc/apt/apt.conf.d/99yes'
  local dnf='dnf install -y -q systemd sudo && echo assumeyes=1 >>/etc/dnf/dnf.conf'
  case $system in
    debian) from=debian:13 setup=$apt heading="Debian and Ubuntu" ;;
    ubuntu) from=ubuntu:24.04 setup=$apt heading="Debian and Ubuntu" ;;
    fedora) from=fedora:43 setup=$dnf heading="Fedora, and RHEL 9 and later" ;;
    alma9) from=almalinux:9 setup=$dnf heading="Fedora, and RHEL 9 and later" ;;
    alma10) from=almalinux:10 setup=$dnf heading="Fedora, and RHEL 9 and later" ;;
    suse) from=opensuse/leap:16.0 setup='zypper -nq install systemd sudo curl tar gzip shadow' heading="Other systems" ;;
    *) usage ;;
  esac
  docker build -q -t "bowerbird-installs-$system" - >/dev/null <<END
FROM $from
RUN $setup
CMD ["/usr/lib/systemd/systemd"]
END
  docker run -d --label "$name" --name "$name-$system" --network "$name" \
    --privileged --cgroupns=private --tmpfs /run --tmpfs /tmp "bowerbird-installs-$system" >/dev/null
  machine=$name-$system
  # Until it has booted, /tmp and the services are not there.
  for _ in $(seq 30); do
    docker exec "$machine" systemctl is-system-running --wait 2>/dev/null | grep -qE 'running|degraded' && break
    sleep 1
  done
  if [ "$mode" = local ]; then
    docker cp -q "$work/ca.crt" "$machine:/ca.crt"
    on <<'END'
for folder in /usr/local/share/ca-certificates /etc/pki/ca-trust/source/anchors /etc/pki/trust/anchors; do
  if [ -d "$folder" ]; then cp /ca.crt "$folder/"; fi
done
if command -v update-ca-trust; then update-ca-trust; else update-ca-certificates; fi
END
  fi
}

on() { docker exec -i "$machine" bash -euo pipefail >>"$work/log" 2>&1; }
post() { # path, body: with the session, once there is one
  docker exec -i "$machine" curl -fsS -m 30 -H 'Content-Type: application/json' ${session:+-H "Authorization: Bearer $session"} \
    -d "$2" "http://127.0.0.1:7979$1" 2>>"$work/log"
}
pid() { docker exec "$machine" systemctl show bowerbird -p MainPID --value; }

check() { # what, then a command that says whether it holds
  local what=$1 result=ok
  shift
  : >"$work/log"
  "$@" || result=FAILED
  printf '%s\t%s\t%s\n' "$system" "$what" "$result" >>"$work/results"
  printf '%-7s %-32s %s\n' "$system" "$what" "$result"
  [ "$result" = ok ] || { tail -n 25 "$work/log" | sed 's/^/    /'; echo; return 1; }
}

installs() { steps sh "$heading" | on; }
# The test asks the metadata service nothing.
drop_in() {
  steps ini "Name your folders and start it" >"$work/drop-in" || return 1
  docker cp -q "$work/drop-in" "$machine:/drop-in" && on <<'END'
getent passwd 1000 || useradd -u 1000 media
mkdir -p /mnt/films /mnt/shows /mnt/downloads/films /mnt/downloads/shows /srv/films /etc/systemd/system/bowerbird.service.d
chown -R 1000:1000 /mnt /srv/films
cp /drop-in /etc/systemd/system/bowerbird.service.d/override.conf
echo '127.0.0.1 relay.bowerbird.sh' >>/etc/hosts
systemctl daemon-reload
END
}
starts() { steps sh "Name your folders and start it" | on; }
answers() {
  on <<'END'
for _ in $(seq 60); do
  if curl -fsS -o /dev/null http://127.0.0.1:7979/; then exit; fi
  sleep 1
done
journalctl -u bowerbird --no-pager | tail -n 20
exit 1
END
}
account='{"email": "test@example.com", "password": "a made-up test password"}'
signs_up() { session=$(post /auth/setup "$account" | jq -er .session); }
signs_in() { session= && session=$(post /auth/sign-in "$account" | jq -er .session); }
# Bowerbird tries each folder with files of its own, once it is out of Shadow and has a download client.
goes_active() {
  post /api/v1/operations/settings_save '{"values": {"server.mode": "active", "qbittorrent.url": "http://127.0.0.1:9"}}' >>"$work/log" &&
    sleep 3 && answers
}
places() { # library folder, download folder, what its answer must be
  post /api/v1/operations/media_path_check "{\"path\": \"$1\", \"download_folder\": \"$2\"}" | tee -a "$work/log" | jq -e "$3" >/dev/null
}
# As Bowerbird's user, among the folders the unit gives it. The check above counts a shared copy too.
hardlinks() { # library folder, download folder
  places "$1" "$2" '.found.read_only == false and .copies == false' && on <<END
touch $2/one
chown 1000:1000 $2/one
nsenter -t $(pid) -m -S 1000 -G 1000 ln $2/one $1/one
[ $2/one -ef $1/one ]
END
}
# The drop-in's lines for another address, with their # taken off.
listens() {
  on <<'END' && answers && on <<<'! curl -fsS -m 5 -o /dev/null "$(cat /tmp/outside)"'
echo "http://$(getent ahostsv4 "$HOSTNAME" | awk "NR == 1 {print \$1}"):7979/" >/tmp/outside
curl -fsS -o /dev/null "$(cat /tmp/outside)"
sed -i 's/^# \(ExecStart=\)/\1/; s/^#   --/  --/' /etc/systemd/system/bowerbird.service.d/override.conf
systemctl daemon-reload
systemctl restart bowerbird
END
}
updates() {
  local before
  before=$(pid)
  newest 1.0.2
  case $heading in
    Debian*) on <<<'apt-get update && unattended-upgrade -v' ;;
    Fedora*) on <<<'dnf upgrade --refresh' ;;
    *) { steps sh "$heading" | grep -v useradd; echo 'systemctl daemon-reload; systemctl restart bowerbird'; } | on ;;
  esac && [ "$(pid)" != "$before" ]
}
removes() {
  case $heading in Debian*) on <<<'apt-get remove bowerbird' ;; *) on <<<'dnf remove bowerbird' ;; esac && on <<'END'
! systemctl is-active bowerbird
[ -s /var/lib/bowerbird/config/bowerbird.db ]
END
}

run() {
  session=
  machine
  check "install" installs || return 0
  check "drop-in" drop_in || return 0
  check "start" starts || return 0
  check "the page answers" answers || return 0
  check "setup" signs_up || return 0
  check "active, after a restart" goes_active || return 0
  check "films: write and hardlink" hardlinks /mnt/films /mnt/downloads/films || true
  check "shows: write and hardlink" hardlinks /mnt/shows /mnt/downloads/shows || true
  check "a folder not named is refused" places /srv/films /mnt/downloads/films '.found.read_only == true or .error != null' || true
  check "another listen address" listens || true
  if [ "$mode" = local ]; then
    check "update, with a restart" updates || true
    check "the page answers after it" answers || true
    check "the account is still there" signs_in || true
  fi
  [ "$heading" = "Other systems" ] || check "remove leaves the data" removes || true
}
# --- All of them -----------------------------------------------------------------------------------

arch=$(docker version --format '{{.Server.Arch}}')
if [ "$mode" = local ]; then build; fi
for system in "$@"; do
  if [ "$mode" = local ]; then newest 1.0.1; fi
  run
  docker rm -f "$machine" >/dev/null
done

echo
awk -F'\t' '!($1 in total) {order[++n] = $1} {total[$1]++} $3 != "ok" {bad[$1] = bad[$1] (bad[$1] ? ", " : "") $2}
  END {
    printf "%-7s %6s  %s\n", "System", "Checks", "Failed"
    for (i = 1; i <= n; i++) printf "%-7s %6d  %s\n", order[i], total[order[i]], bad[order[i]] ? bad[order[i]] : "none"
  }' "$work/results"
! grep -q 'FAILED$' "$work/results"
