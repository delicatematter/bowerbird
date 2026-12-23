<img src="docs/banner.png" alt="Bowerbird, a film and show library manager" width="100%" />

# Bowerbird

Bowerbird manages your film and show library. It keeps the library organized, fills in what is missing and finds better copies. It is for people who run their own media server.

It is one static Rust binary that replaces Prowlarr, Sonarr, Radarr and Unpackerr. Your AI agent sets it up and runs it over MCP. You browse the library and ask for things in the web UI.

<!-- Library screenshot goes here. Save it as docs/library.png, then replace this comment with:
![The Library page](docs/library.png)
-->

## Install

Docker Compose:

```yaml
services:
  bowerbird:
    image: ghcr.io/delicatematter/bowerbird:latest
    user: "0:0"
    # Bowerbird writes only to the folders below. It keeps one right: to reach files of other users.
    read_only: true
    cap_drop: [ALL]
    cap_add: [DAC_OVERRIDE]
    security_opt: ["no-new-privileges:true"]
    restart: unless-stopped
    ports:
      - "7979:7979"
    volumes:
      # The database and your settings: what is in your library and what you asked for.
      # Back it up.
      - state:/state
      # Your passwords and API keys, one encrypted file each.
      - secrets:/secrets
      # Copies of answers from other services, so they are not asked again.
      # Safe to delete.
      - cache:/cache
      # The key that opens the secrets, made on the first start.
      # Bowerbird cannot start without it. Back it up apart from the secrets.
      - key:/key
      # Your films and shows. qBittorrent must see this folder at the same path.
      # Give it its own folder here, like /media/incoming, outside the library folders:
      # if they overlap, removing an item in qBittorrent could remove a library file.
      - /path/to/media:/media

volumes:
  state:
  secrets:
  cache:
  key:
```

Or `docker run`:

```sh
docker run -d --name bowerbird --user 0:0 --restart unless-stopped \
  --read-only --cap-drop ALL --cap-add DAC_OVERRIDE --security-opt no-new-privileges \
  -p 7979:7979 \
  -v bowerbird-state:/state -v bowerbird-secrets:/secrets \
  -v bowerbird-cache:/cache -v bowerbird-key:/key \
  -v /path/to/media:/media \
  ghcr.io/delicatematter/bowerbird:latest
```

qBittorrent must already run beside it and see the same media folder. Then open `http://<machine>:7979`, create your account and walk through setup.

## Setup

- Start in Shadow mode if you already run Radarr and Sonarr. In the Import step, turn on Start in Shadow before you press Import.
- In Shadow, Bowerbird picks releases but acts on none of them. The Compare page shows where its picks differ from theirs.
- When you are ready, press Go Active on the Compare page and stop Radarr and Sonarr. Avoid running both at the same time.

### Adding trackers

Let your [agent](#agents) do it. A tracker needs an adapter, which is a script. Give your agent the site's address and point it at [ADD_TRACKER.md](ADD_TRACKER.md).

Torznab, UNIT3D and NexusPHP sites need no script. Add them yourself in Settings > Trackers.

## Tuning & Organizing

- The Tuner, in Settings, decides which release Bowerbird picks. You set the quality and sizes you accept, and what earns extra points. The goal is the best file at a size you are happy with.
- The Library Organizer changes many films and shows at once. Press Organize on the Library page to change their profile, move them, lock them against upgrades or remove them. The goal is a tidy library without going through it one title at a time.

## Agents

Claude needs an HTTPS address for Bowerbird. [Tailscale](https://tailscale.com) can give you one:

1. On the machine that runs Bowerbird, run `tailscale funnel --bg 7979`. The address it prints is open to the internet, so create your account first and use a strong password.
2. In Settings > Advanced, set `public_url` to that address and save.

Claude mobile app:

1. On [claude.ai](https://claude.ai/customize/connectors), add a custom connector with the address `https://<machine>.<tailnet>.ts.net/mcp`.
2. Sign in to Bowerbird and allow it. The connector then works in the app on your phone too.

Claude CLI:

```sh
claude mcp add --scope user --transport http bowerbird https://<machine>.<tailnet>.ts.net/mcp
claude mcp login bowerbird
```

If you only use the CLI, run `tailscale serve --bg 7979` in step 1 instead. That address is open only to your own devices.

## Security

- The image is built from scratch: one static binary, no shell, no package manager, no system libraries.
- Few dependencies. CI refuses one with a known advisory or an unapproved license.
- Automated patching: updates are opened, tested and merged by a bot, and each merge publishes a new image.
- No anonymous access: every page and every API call needs a sign-in, from the first start. An agent gets its own Token, which a signed-in person must allow.
- Sign in with a password or through OIDC.
- Secrets are encrypted before they are stored and are never shown again.
- HTTPS is built in, through Let's Encrypt. It is off until you set it up, and it needs a public DNS name that reaches Bowerbird on port 443.
- The metadata relay needs no account. A call carries Bowerbird's version, a random install id and the title being looked up.
- Images are signed by GitHub and come with a list of what they contain. See [how to verify one](docs/release.md#verify-an-image).
- To report a security problem, see [SECURITY.md](SECURITY.md).

## Docs

- [How it behaves](BEHAVIORS.md)
- [Metrics and alerts](docs/metrics.md)
- [Ideas for later](IDEAS.md)
- [Report a bug or ask for a feature](CONTRIBUTING.md)

## License

[MIT](LICENSE)
