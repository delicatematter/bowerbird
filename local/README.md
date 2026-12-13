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

The first start writes the key to `key/key.txt`; without it the Secrets cannot be opened, and Bowerbird refuses to start. Back it up apart from `secrets/`.

qBittorrent needs no password from Bowerbird; from the host it wants the temporary one in `docker compose -f local/compose.yaml logs qbittorrent`.

## Secrets

Type a Secret on its field in Settings, or send one from a file without showing it, with a Session from `/auth/sign-in`:

```sh
read -rs PASSWORD
SESSION=$(jq -n --arg password "$PASSWORD" '{email: "<your email>", password: $password}' \
  | curl -fsS --json @- http://127.0.0.1:7979/auth/sign-in | jq -r .session)
jq -Rs '{secrets: {"indexer.tracker_one.access.api_key": .}}' < file \
  | curl -fsS -H "Authorization: Bearer $SESSION" --json @- http://127.0.0.1:7979/api/v1/operations/settings_save
```

Or offline, with Bowerbird stopped: `age -r <recipient> -o ~/.config/bowerbird-local/secrets/<name>.age < file`, the recipient from Settings > Advanced.

## Indexers

Settings > Indexers > Trackers: Add, the key in its field, Save. Or copy the tracker's example into `~/.config/bowerbird-local/state/config/indexers/` and set its Secrets. An Indexer whose Secret is not set reads Off and Bowerbird starts without it.

| Tracker | Secrets | Example |
|---|---|---|
| Tracker One | `indexer.tracker_one.access.api_key` | [`indexers/tracker_one.yaml.example`](indexers/tracker_one.yaml.example) |
| Tracker Two | `indexer.tracker_two.access.username`, `.password`; or `.cookie` | [`indexers/tracker_two.yaml.example`](indexers/tracker_two.yaml.example) |
| Tracker Three | `indexer.tracker_three.access.username`, `.password` | [`indexers/tracker_three.yaml.example`](indexers/tracker_three.yaml.example) |

Prowlarr and Bowerbird behind one public address count together against a tracker's limits.
