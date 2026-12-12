# local

Bowerbird from this checkout beside a real qBittorrent. qBittorrent is the image server runs: private trackers accept only client versions they know.

```sh
mkdir -p ~/.config/bowerbird-local/{config,data,secrets,qbittorrent} ~/Downloads/library/{downloads,movies,series,standup}
cp local/settings.example.yaml ~/.config/bowerbird-local/settings.yaml
BOWERBIRD_COMMIT=$(git rev-parse HEAD) docker compose -f local/compose.yaml up -d --build   # start
open http://127.0.0.1:7979   # first visit: create the account; Media paths /library/movies, /library/series, /library/standup
docker compose -f local/compose.yaml down   # stop
docker compose -f local/compose.yaml down && rm -rf ~/.config/bowerbird-local/{data,qbittorrent}   # wipe
```

| Variable | Default |
|---|---|
| `BOWERBIRD_LOCAL_SETTINGS`, `_CONFIG`, `_DATA`, `_SECRETS` (mounted at `/secrets`) | `~/.config/bowerbird-local/settings.yaml`, `config/`, `data/`, `secrets/` |
| `QBITTORRENT_LOCAL_CONFIG` | `~/.config/bowerbird-local/qbittorrent` |
| `LIBRARY`, at `/library` in both containers | `~/Downloads/library` |
| `BOWERBIRD_PORT`, `QBITTORRENT_PORT` (127.0.0.1 only) | `7979`, `8080` |

qBittorrent needs no password from Bowerbird; from the host it wants the temporary one in `docker compose -f local/compose.yaml logs qbittorrent`. A real Indexer: `real-tracker.yaml.example`.
