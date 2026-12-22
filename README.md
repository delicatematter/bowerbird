<p align="center">
  <img src="ui/public/bowerbird-icon.svg" alt="Bowerbird logo" width="128" />
</p>

# Bowerbird

Bowerbird manages your film and show library. It is for people who run their own media server.

It is one static Rust binary that replaces Prowlarr, Sonarr, Radarr and Unpackerr. Your AI agent sets it up and runs it over MCP. You browse the library and ask for things in the web UI.

```mermaid
flowchart LR
  you([You]) -- web UI --> B[Bowerbird]
  agent([Your agent]) -- MCP --> B
  B -- search --> trackers[Trackers]
  B -- download --> qb[qBittorrent]
  B -- file --> lib[(Library)]
  lib --> players[Jellyfin or Plex]
```

<!-- Library screenshot goes here. Save it as docs/library.png, then replace this comment with:
![The Library page](docs/library.png)
-->

## Try it

You need Docker with Compose, and an account on a site Bowerbird has an Adapter for. For any other site, your agent can [write an adapter](docs/adapters.md).

This builds Bowerbird and starts it beside its own qBittorrent. The first build takes about 10 minutes. Run it from a clone of this repo:

```sh
mkdir -p ~/.config/bowerbird-local/{state,secrets,cache,key,qbittorrent} ~/Downloads/library/{downloads,movies,series}
chmod 700 ~/.config/bowerbird-local/{secrets,key}
cp local/settings.example.yaml ~/.config/bowerbird-local/state/settings.yaml
docker compose -f local/compose.yaml up -d --build
```

1. Open <http://127.0.0.1:7979> and create your account.
2. Add `/library/movies` for films and `/library/series` for shows.
3. Add your tracker in Settings > Trackers.
4. Connect your agent to `http://127.0.0.1:7979/mcp`. In Claude Code:

```sh
claude mcp add --transport http bowerbird http://127.0.0.1:7979/mcp
```

To use other folders or ports, stop it or wipe it, see [local/README.md](local/README.md).

## Docs

- [How it behaves](BEHAVIORS.md)
- [Add a tracker](docs/adapters.md)
- [Metrics and alerts](docs/metrics.md)
- [Architecture notes](docs/architecture/README.md)
- [Working on Bowerbird](AGENTS.md)
