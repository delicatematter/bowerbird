# local

Bowerbird from this checkout beside a real qBittorrent. qBittorrent's version is pinned: private trackers accept only client versions they know.

```sh
mkdir -p ~/.config/bowerbird-local/{state,secrets,cache,key,qbittorrent} ~/Downloads/library/{downloads,movies,series,standup}
chmod 700 ~/.config/bowerbird-local/{secrets,key}
cp local/settings.example.yaml ~/.config/bowerbird-local/state/settings.yaml
BOWERBIRD_COMMIT=$(git rev-parse HEAD) docker compose -f local/compose.yaml up -d --build   # start
open http://127.0.0.1:7979   # first visit: create the account; Media paths, in order: /library/standup for films and shows tagged standup, /library/series for shows, /library/movies for films
docker compose -f local/compose.yaml down   # stop
docker compose -f local/compose.yaml down && rm -rf ~/.config/bowerbird-local/{state,secrets,cache,key,qbittorrent}   # wipe
```

| Variable | Default |
|---|---|
| `BOWERBIRD_LOCAL`: `state/`, `secrets/`, `cache/`, `key/` under it, at `/state`, `/secrets`, `/cache`, `/key` | `~/.config/bowerbird-local` |
| `QBITTORRENT_LOCAL_CONFIG` | `~/.config/bowerbird-local/qbittorrent` |
| `LIBRARY`, at `/library` in both containers | `~/Downloads/library` |
| `BOWERBIRD_PORT`, `QBITTORRENT_PORT` (127.0.0.1 only) | `7979`, `8080` |

Each compose project (`-p`, default `bowerbird-local`) builds in its own cargo target cache, `<project>-target`, so worktrees building at once do not reuse each other's artifacts; cargo's home (registry, lock) is shared. The cost: a project's first build is cold (about 8 minutes alone, 10 with another beside it) and its cache takes about 1 GB. Remove a finished project's cache with `docker builder prune -f --filter 'description~="/<project>-target"'`.

The first start writes the key to `key/key`; without it the Secrets cannot be opened, and Bowerbird refuses to start. Back it up apart from `secrets/`.

qBittorrent needs no password from Bowerbird; from the host it wants the temporary one in `docker compose -f local/compose.yaml logs qbittorrent`.

## A proof instance

`local/proof.sh <port> <folder>` starts a proof instance: this checkout's `target/debug/bowerbird` with no Docker, no qBittorrent and no Tracker. It prints the PID to stop. It writes [`proof.yaml`](proof.yaml) as its `settings.yaml` at every start, so Library and Media paths saved in it are gone after a restart, and it ignores every `BOWERBIRD_` variable in the caller's environment. That file sends films and shows through the relay, with no relay address, so no Metadata source is called. Titles come from files a scan adopts; they have no poster, so the browser fetches none either. The Local run above stays live: it calls the real Metadata sources.

## Secrets

Type a Secret on its field in Settings, or send one from a file without showing it, with a Session from `/auth/sign-in`:

```sh
read -rs PASSWORD
SESSION=$(jq -n --arg password "$PASSWORD" '{email: "<your email>", password: $password}' \
  | curl -fsS --json @- http://127.0.0.1:7979/auth/sign-in | jq -r .session)
jq -Rs '{secrets: {"tracker.tracker_one.access.api_key": .}}' < file \
  | curl -fsS -H "Authorization: Bearer $SESSION" --json @- http://127.0.0.1:7979/api/v1/operations/settings_save
```

Or on the machine, with Bowerbird running or not: `docker compose -f local/compose.yaml exec -T bowerbird /bowerbird secret set <name> < file`.

## Trackers

Settings > Trackers > Add tracker: Add, the key in its field, Save. Or copy the tracker's example into `~/.config/bowerbird-local/state/config/trackers/` and set its Secrets. A Tracker whose Secret is not set reads Not set up, and Bowerbird starts without it.

| Tracker | Secrets | Example |
|---|---|---|
| Tracker One | `tracker.tracker_one.access.api_key` | [`trackers/tracker_one.yaml.example`](trackers/tracker_one.yaml.example) |
| Tracker Two | `tracker.tracker_two.access.username`, `.password` | [`trackers/tracker_two.yaml.example`](trackers/tracker_two.yaml.example) |
| Tracker Three | `tracker.tracker_three.access.username`, `.password` | [`trackers/tracker_three.yaml.example`](trackers/tracker_three.yaml.example) |

Prowlarr and Bowerbird behind one public address count together against a tracker's limits.
