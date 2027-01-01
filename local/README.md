# Run Bowerbird locally

How to run Bowerbird from this checkout beside a real qBittorrent, to try a change by hand before it ships. The setup keeps its files outside the checkout and is reached only from this computer.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/diagrams/local-dark.svg">
  <img src="../docs/diagrams/local-light.svg" alt="The browser opens Bowerbird on port 7979 and qBittorrent on port 8080. Bowerbird reaches qBittorrent without a password, the browser needs one. Both containers see the same library folder. Bowerbird's state, secrets, cache and key are in the config folder.">
</picture>

## Start, stop and wipe

```sh
mkdir -p ~/.config/bowerbird-local/{state/config,secrets,cache,key,qbittorrent} ~/Downloads/library/{downloads,movies,series}
chmod 700 ~/.config/bowerbird-local/{secrets,key}
cp local/settings.example.yaml ~/.config/bowerbird-local/state/config/settings.yaml
BOWERBIRD_COMMIT=$(git rev-parse HEAD) docker compose -f local/compose.yaml up -d --build   # start
open http://127.0.0.1:7979
docker compose -f local/compose.yaml down   # stop
docker compose -f local/compose.yaml down && rm -rf ~/.config/bowerbird-local/{state,secrets,cache,key,qbittorrent}   # wipe
```

On the first visit, create the account. Then add the media paths: `/library/movies` for films and `/library/series` for shows, each with `/library/downloads` as its download folder.

The first start writes the key to `key/key`. Without it the secrets cannot be opened, and Bowerbird refuses to start. Back it up apart from `secrets/`.

Bowerbird reaches qBittorrent without a password. To open qBittorrent yourself, use the temporary password in `docker compose -f local/compose.yaml logs qbittorrent`. Its version is pinned, because private trackers accept only client versions they know.

## Change ports and folders

| Variable | Default |
|---|---|
| `BOWERBIRD_LOCAL`: holds `state/`, `secrets/`, `cache/` and `key/`, mounted at `/state`, `/secrets`, `/cache` and `/key` | `~/.config/bowerbird-local` |
| `QBITTORRENT_LOCAL_CONFIG` | `~/.config/bowerbird-local/qbittorrent` |
| `LIBRARY`: at `/library` in both containers | `~/Downloads/library` |
| `BOWERBIRD_PORT`, `QBITTORRENT_PORT`: on 127.0.0.1 only | `7979`, `8080` |

`settings.yaml` has the port in `server.public_url` too. Change both, or agents cannot sign in.

## Build several checkouts

Each compose project (`-p`, default `bowerbird-local`) has its own build cache, `<project>-target`. Checkouts that build at once then do not use each other's files. Only cargo's package cache is shared. So a project's first build takes several minutes, and its cache takes about 1 GB. Remove the cache of a project you are done with:

```sh
docker builder prune -f --filter 'description~="/<project>-target"'
```

## Without Docker

The binary keeps its files at `/state`, `/secrets`, `/cache` and `/key` unless you say where:

```sh
(cd ui && pnpm install && pnpm build)
D=~/.config/bowerbird-local
BOWERBIRD_SERVER__LISTEN=127.0.0.1:7979 cargo run --release -p bowerbird -- \
  --state-folder $D/state --secrets-folder $D/secrets --cache-folder $D/cache --key-folder $D/key
```

## Set a secret

Type it on its field in Settings. Or set it on the machine, with Bowerbird running or not:

```sh
docker compose -f local/compose.yaml exec -T bowerbird /bowerbird secret set <name> < file
```

Or send it from a file over HTTP without showing it, with a session from `/auth/sign-in`:

```sh
read -rs PASSWORD
SESSION=$(jq -n --arg password "$PASSWORD" '{email: "<your email>", password: $password}' \
  | curl -fsS --json @- http://127.0.0.1:7979/auth/sign-in | jq -r .session)
jq -Rs '{secrets: {"tracker.<id>.api_key": .}}' < file \
  | curl -fsS -H "Authorization: Bearer $SESSION" --json @- http://127.0.0.1:7979/api/v1/operations/settings_save
```

## Add a tracker

Go to Settings > Trackers, press Add tracker, pick an adapter, fill in its fields and press Add tracker. A site that no adapter fits needs one first: [adapters.md](../docs/adapters.md). A tracker whose secret is not set reads Not checked, and Bowerbird starts without it.

Prowlarr and Bowerbird behind one public address count together against a tracker's limits.
