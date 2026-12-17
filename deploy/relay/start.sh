#!/bin/sh
# The hosted relay's entrypoint. The Worker passes the keys as environment variables; the relay
# reads keys only from files, and `env -u` keeps them out of its own environment.
set -eu
umask 077
: "${TMDB_TOKEN:?}" "${TVDB_KEY:?}"
printf '%s' "$TMDB_TOKEN" > /secrets/tmdb.token
printf '%s' "$TVDB_KEY" > /secrets/tvdb.key
exec env -u TMDB_TOKEN -u TVDB_KEY /bowerbird-relay /config/relay.toml
