#!/usr/bin/env bash
# Refuses text for GitHub that holds a session link, a home folder, an email address or a private
# network address.
#   leak-check.sh text <name>            reads stdin; <name> is what the message calls it
#   leak-check.sh commits <rev-list arguments>
#   leak-check.sh pull-request <branch>  its open pull requests; needs GITHUB_TOKEN
set -euo pipefail
export LC_ALL=C
failed=0

octet='(25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])'
v4="(10\\.$octet|192\\.168|172\\.(1[6-9]|2[0-9]|3[01])|100\\.(6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7])|169\\.254)\\.$octet\\.$octet"

# refuse <name> <what> <pattern> [<allowed>] < text
refuse() {
  local found
  found=$(grep -aoiE -- "$3" | grep -aviE -- "${4:-^$}" | sort -u) || return 0
  failed=1
  echo "$1 holds $2" >&2
  # A run's log is as public as the text.
  [ -n "${CI:-}" ] || sed 's/^/    /' <<<"$found" >&2
}

text() {
  local body
  body=$(cat)
  refuse "$1" 'a session link: leave it out' \
    '^[[:space:]]*Claude-Session:.*|claude\.ai/(code|chat|share|public|artifacts?)/[a-z0-9].*|session_[0-9a-z]{20,}' <<<"$body"
  refuse "$1" 'a home folder with a user name: write ~' \
    '(^|[^a-z0-9_./-]|file://)/(Users|home)/[a-z0-9][a-z0-9._-]*|[a-z]:\\Users\\[a-z0-9._-]+' \
    '[/\](runner|shared|user|username|name|you|me|example)$' <<<"$body"
  # A picture's double-size name and a systemd unit look like addresses.
  refuse "$1" 'an email address: use a noreply one, or example.com' \
    '[a-z0-9._%+-]+@[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z]{2,}' \
    '^(noreply|no-reply|git)@|@users\.noreply\.github\.com$|[@.]example\.(com|org|net)$|\.(example|test|invalid|png|jpg|webp|svg|service)$' <<<"$body"
  # The ranges themselves are public knowledge.
  refuse "$1" 'a private network address: use 192.0.2.1 or 2001:db8::1' \
    "(^|[^0-9.])$v4(/[0-9]+)?([^0-9.]|\\.[^0-9]|\\.?$)|(^|[^0-9a-z:])(f[cd][0-9a-f]{2}|fe80):[0-9a-f:]*:[0-9a-f]*(/[0-9]+)?" \
    '(^|[^0-9])(10\.0\.0\.0/8|172\.16\.0\.0/12|192\.168\.0\.0/16|100\.64\.0\.0/10|169\.254\.0\.0/16)|(fc00::/7|fd00::/8|fe80::/10)' <<<"$body"
}

commits() {
  local sha shas
  shas=$(git rev-list "$@")
  for sha in $shas; do
    text "the message of commit ${sha:0:9}" < <(git log -1 --format=%B "$sha")
  done
}

pull_request() {
  local found
  found=$(curl -fsS --retry 3 -G "$GITHUB_API_URL/repos/$GITHUB_REPOSITORY/pulls" \
    -H "Authorization: Bearer $GITHUB_TOKEN" -H 'Accept: application/vnd.github+json' \
    --data-urlencode "head=$GITHUB_REPOSITORY_OWNER:$1")
  text "the pull request's title or body" < <(jq -r '.[] | .title, .body // ""' <<<"$found")
}

case ${1:-} in
  text) text "$2" ;;
  commits) shift; commits "$@" ;;
  pull-request) pull_request "$2" ;;
  *) echo "usage: leak-check.sh text <name> | commits <range> | pull-request <branch>" >&2; exit 2 ;;
esac
exit $failed
