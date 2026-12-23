#!/usr/bin/env bash
# Refuses an email address, a home folder, a private network address or a secret in what GitHub
# shows. It says which and where, never the text: a run's log is as public.
#   leak-check.sh text <name>            reads stdin; <name> is what the message calls it
#   leak-check.sh commits <rev-list arguments>
#   leak-check.sh pull-request <branch>  its open pull requests; needs GITHUB_TOKEN
#   leak-check.sh files                  secrets in the tree; source_rules.rs has the rest
set -euo pipefail
export LC_ALL=C
failed=0

octet='(25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])'
v4="(10\\.$octet|192\\.168|172\\.(1[6-9]|2[0-9]|3[01])|100\\.(6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7])|169\\.254)\\.$octet\\.$octet"
secret='-----BEGIN ([A-Z]+ )*PRIVATE KEY|AGE-SECRET-KEY-1[0-9A-Z]{50}|gh[pousr]_[A-Za-z0-9]{30}|github_pat_[A-Za-z0-9_]{40}|sk-ant-[A-Za-z0-9_-]{30}|(AKIA|ASIA)[0-9A-Z]{16}|xox[abeoprs]-[A-Za-z0-9-]{20}|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{20}'

# refuse <name> <what> <pattern> [<allowed>] < text
refuse() {
  local found code=0
  found=$(grep -aoiE -e "$3") || code=$?
  # 1 is no match; more is a grep that failed.
  [ "$code" -le 1 ] || exit "$code"
  [ -n "$found" ] || return 0
  code=0
  found=$(grep -aviE -e "${4:-^$}" <<<"$found") || code=$?
  [ "$code" -le 1 ] || exit "$code"
  [ -n "$found" ] || return 0
  failed=1
  echo "$1 holds $2" >&2
}

text() {
  local body
  body=$(cat)
  refuse "$1" 'a home folder with a user name: write ~' \
    '(^|[^a-z0-9_./-]|file://)/(Users|home)/[a-z0-9][a-z0-9._-]*|[a-z]:\\Users\\[a-z0-9._-]+' \
    '[/\](runner|shared|user|username|name|you|me|example)$' <<<"$body"
  # A picture's double-size name and a systemd unit look like addresses.
  refuse "$1" 'an email address: use a noreply one, or example.com' \
    '[a-z0-9._%+-]+@[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z]{2,}' \
    '^(noreply|no-reply|git)@|@users\.noreply\.github\.com$|[@.]example\.(com|org|net)$|\.(example|test|invalid|png|jpg|webp|svg|service)$' <<<"$body"
  # The ranges themselves are public knowledge. They go first: a match would take the space that
  # the address after it needs.
  body=$(sed -E 's#(^|[^0-9.])(10\.0\.0\.0/8|172\.16\.0\.0/12|192\.168\.0\.0/16|100\.64\.0\.0/10|169\.254\.0\.0/16)#\1range#g
    s#(^|[^0-9a-z:])(fc00::/7|fd00::/8|fe80::/10)#\1range#g' <<<"$body")
  refuse "$1" 'a private network address: use 192.0.2.1 or 2001:db8::1' \
    "(^|[^0-9.])$v4(/[0-9]+)?([^0-9.]|\\.[^0-9]|\\.?$)|(^|[^0-9a-z:])(f[cd][0-9a-f]{2}|fe80):[0-9a-f:]*:[0-9a-f]*(/[0-9]+)?" <<<"$body"
  refuse "$1" 'a secret' "$secret" <<<"$body"
}

commits() {
  local sha shas message people
  shas=$(git rev-list "$@")
  for sha in $shas; do
    message=$(git log -1 --format=%B "$sha")
    people=$(git log -1 --format='%an%n%ae%n%cn%n%ce' "$sha")
    text "the message of commit ${sha:0:9}" <<<"$message"
    text "the author or committer of commit ${sha:0:9}" <<<"$people"
  done
}

pull_request() {
  local found
  found=$(curl -fsS --retry 3 -G "$GITHUB_API_URL/repos/$GITHUB_REPOSITORY/pulls" \
    -H "Authorization: Bearer $GITHUB_TOKEN" -H 'Accept: application/vnd.github+json' \
    --data-urlencode "head=$GITHUB_REPOSITORY_OWNER:$1")
  found=$(jq -r '.[] | .title, .body // ""' <<<"$found")
  text "the pull request's title or body" <<<"$found"
}

files() {
  local found code=0
  # The first is a made-up key; the second spells its samples.
  found=$(git grep -alE -e "$secret" -- . \
    ':!crates/bowerbird/tests/fixtures/kept_state/key/key.txt' ':!.github/leak-check-test.sh') || code=$?
  [ "$code" -le 1 ] || exit "$code"
  [ -z "$found" ] || { failed=1; sed 's/$/ holds a secret/' <<<"$found" >&2; }
}

case ${1:-} in
  text) text "$2" ;;
  commits) shift; commits "$@" ;;
  pull-request) pull_request "$2" ;;
  files) files ;;
  *) echo "usage: leak-check.sh text <name> | commits <range> | pull-request <branch> | files" >&2; exit 2 ;;
esac
exit $failed
