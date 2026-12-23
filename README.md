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

## Agents

MCP is how an AI app uses other programs. Connect Bowerbird to Claude and you can ask it to find a film, add a tracker or explain why a film is still missing.

We recommend [Tailscale](https://tailscale.com). Install it on the machine that runs Bowerbird, your Mac and your phone. With MagicDNS on, the web UI is then at `http://<machine>:7979` on all of them.

Claude calls MCP servers from Anthropic's servers, not from your phone or Mac, so it cannot reach an address inside your tailnet. [Tailscale Funnel](https://tailscale.com/kb/1223/funnel) gives Bowerbird a public HTTPS address. Anyone can open that address, so create your account first and use a strong password.

1. On the machine that runs Bowerbird, run `tailscale funnel --bg 7979`. It prints an address like `https://<machine>.<tailnet>.ts.net`.
2. In Bowerbird, open Settings > Advanced and set `public_url` to that address. Save. Bowerbird restarts by itself.
3. In the Claude app, open Connectors and add a custom connector. Its address is `https://<machine>.<tailnet>.ts.net/mcp`, with no port.
4. Sign in to Bowerbird when Claude asks, and allow it.

A connector you add once works in Claude on your phone and your Mac.

Claude Code runs on your own machine, so it needs no public address. Run `tailscale serve --bg 7979` in place of Funnel: it prints the same kind of address, open only to your tailnet. Set `public_url` to it as in step 2. Then run this, and sign in with `/mcp`:

```sh
claude mcp add --transport http bowerbird https://<machine>.<tailnet>.ts.net/mcp
```

## Importing your library

Setup asks for the folders that hold your films and shows. Bowerbird scans them, lists what it recognizes and looks up the details. A scan never changes your files.

Coming from Sonarr and Radarr? Give the Import step their addresses and API keys. Bowerbird takes in their films, shows and files where they are, and asks for what they monitor. It changes nothing in either one. To import later, press Import on the Library page.

A new install runs in Active. To compare before you switch, turn on Start in Shadow in the Import step, before you press Import. It takes effect at once. Bowerbird then chooses releases but adds nothing to your library, the header reads Shadow, and Compare shows its choices beside theirs. Go Active on the Compare page lists what the switch will do, then switches.

## Adding a tracker

Let your agent add it. A tracker needs an adapter, a small script in the Rhai language that tells Bowerbird how to read the site.

Give your agent the site's address and ask it to add the tracker. Over MCP, it writes the adapter, checks it, tests it against the site and saves it. The steps it follows are in [docs/adapters.md](docs/adapters.md).

If the site speaks Torznab, or runs UNIT3D or NexusPHP, its adapter is already there. In Settings > Trackers press Add, pick the adapter, fill in the site's address and keys, and save. Then press Test.

## Tuning

Settings > Tuner decides which release Bowerbird takes.

- **Profiles** say what you accept. Each is a list of levels, best first. A level is a resolution and a size range per hour, with a target size if you want one. It can take only lossless releases (remuxes and full discs) or only compressed ones.
- **Points** pick between the releases a profile accepts. A higher level adds the most. Size near the target, HDR, language and tracker count too. The highest score wins.
- **Preview** shows about how many files a change would replace, and with what, before you save. Saving alone replaces nothing.

## Docs

- [How it behaves](BEHAVIORS.md)
- [Ideas for later](IDEAS.md)
- [Metrics and alerts](docs/metrics.md)
- [Architecture notes](docs/architecture/README.md)
- [Build and run from source](local/README.md)
- [Working on Bowerbird](AGENTS.md)
- [Report a bug or ask for a feature](CONTRIBUTING.md)

## License

[MIT](LICENSE)
