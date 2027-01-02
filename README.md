<img src="docs/banner.png" alt="Bowerbird manages your media library" width="100%" />

# Bowerbird

Bowerbird manages your media library. It keeps the library organized, fills in what is missing and finds better copies. It is for people who run their own media server.

It is one static Rust binary that replaces Prowlarr, Sonarr, Radarr and Unpackerr. Your AI agent sets it up and runs it over MCP. You browse the library and ask for things in the web UI.

[Install](#install)

![The Library page: posters under a tab for each media path](docs/previews/pictures/library.webp)

<details>
<summary>More pages</summary>

Tagging, webhooks, cleanup

![The Automations page: when each one runs, what it checks and what it does](docs/previews/pictures/automations.webp)

Edit many titles at once

![The Organize library page: a table of titles with their profile and place](docs/previews/pictures/organize.webp)

Quality and size

![The tuner's profiles: sizes and a bar for each level](docs/previews/pictures/profiles.webp)

Size against target

![A show's page: the size of its episodes against the target](docs/previews/pictures/title.webp)

Import from Radarr and Sonarr

![Setup's fourth step: two reels for each media path, turning while its files are scanned](docs/previews/pictures/import.webp)

</details>

## Install

Bowerbird needs every library folder and every download folder, where qBittorrent, Transmission, Deluge or rTorrent saves. In these steps films are in `/mnt/films`, shows in `/mnt/shows` and downloads in `/mnt/downloads`. In setup, each media path names its download folder.

<details open>
<summary>Docker</summary>

Make three folders for Bowerbird first, then give them to the user that owns your media. Change `1000:1000` to that user's ids, which `id` prints, here and in `user:` or `--user` below.

```sh
mkdir config cache key
sudo chown -R 1000:1000 config cache key
```

One mount of `/mnt` gives Bowerbird all three folders and lets it hardlink. From one mount to another it copies each file. The client must see its download folder at the same path, or you set `path_mappings` in Settings > Downloads. If Docker answers `it is not a shared or slave mount`, leave out `:rslave`.

#### Docker Compose

Put this in `compose.yaml`, in the same place, and run `docker compose up -d`:

```yaml
services:
  bowerbird:
    image: ghcr.io/delicatematter/bowerbird:v0
    # The user and group Bowerbird runs as: the ones that own your media.
    user: "1000:1000"
    # The container can change only the folders below.
    read_only: true
    # Bowerbird gets no special Linux rights.
    cap_drop: [ALL]
    # It cannot gain rights later.
    security_opt: ["no-new-privileges:true"]
    restart: unless-stopped
    ports:
      - "7979:7979"
    # What Bowerbird keeps, and your media.
    volumes:
      # The database, your settings, and your passwords and API keys, encrypted. Back it up.
      - ./config:/config
      # Copies of answers from other services. Safe to delete.
      - ./cache:/cache
      # The key that opens the secrets. Back it up apart from them.
      - ./key:/key
      # The folder that holds /mnt/films, /mnt/shows and /mnt/downloads. Bowerbird hardlinks inside
      # one mount. With rslave it sees disks that are mounted or unmounted there later.
      - /mnt:/mnt:rslave
```

To update, run `docker compose pull` and `docker compose up -d`.

#### docker run

```sh
docker run -d --name bowerbird --restart unless-stopped \
  --user 1000:1000 \
  --read-only \
  --cap-drop ALL \
  --security-opt no-new-privileges \
  -p 7979:7979 \
  -v "$PWD/config:/config" \
  -v "$PWD/cache:/cache" \
  -v "$PWD/key:/key" \
  -v /mnt:/mnt:rslave \
  ghcr.io/delicatematter/bowerbird:v0
```

To update, run `docker pull ghcr.io/delicatematter/bowerbird:v0`, `docker stop bowerbird` and `docker rm bowerbird`, then the command above again.

There is a release a day. With `v0`, an update never brings a new major version. That one can need changes from you, so you move to it yourself, by changing the tag. `latest` moves to it with any update, and `v0.19` stays on one minor version. A single release, like `v0.19.9`, is kept for 90 days only.

</details>

<details>
<summary>Linux</summary>

For a system with systemd. Install Bowerbird, then name your folders and start it.

#### Debian and Ubuntu

```sh
sudo curl -fLo /usr/share/keyrings/bowerbird.asc \
  https://github.com/delicatematter/bowerbird/releases/latest/download/bowerbird.asc
sudo tee /etc/apt/sources.list.d/bowerbird.sources <<'END'
Types: deb
URIs: https://github.com/delicatematter/bowerbird/releases/
Suites: latest/download/
Signed-By: /usr/share/keyrings/bowerbird.asc
END
sudo apt update
sudo apt install bowerbird
```

`apt upgrade` then updates it with everything else. For nightly updates by `unattended-upgrades`, also run:

```sh
sudo tee /etc/apt/apt.conf.d/52bowerbird <<'END'
Unattended-Upgrade::Origins-Pattern { "origin=Bowerbird"; };
END
```

#### Fedora, and RHEL 9 and later

```sh
sudo curl -fLo /etc/pki/rpm-gpg/RPM-GPG-KEY-bowerbird \
  https://github.com/delicatematter/bowerbird/releases/latest/download/bowerbird.asc
sudo tee /etc/yum.repos.d/bowerbird.repo <<'END'
[bowerbird]
name=Bowerbird
baseurl=https://bowerbird.sh/rpm/
gpgkey=file:///etc/pki/rpm-gpg/RPM-GPG-KEY-bowerbird
# The list of packages is signed, and holds the checksum of each.
repo_gpgcheck=1
gpgcheck=0
END
sudo dnf install bowerbird
```

`dnf upgrade` then updates it with everything else, and so does `dnf-automatic`.

#### Other systems

On an ARM machine, change `amd64` to `arm64`.

```sh
curl -fLO \
  https://github.com/delicatematter/bowerbird/releases/latest/download/bowerbird-linux-amd64.tgz
tar -xzf bowerbird-linux-amd64.tgz
sudo install bowerbird /usr/local/bin/
sudo install -m 644 bowerbird.service /etc/systemd/system/
sudo useradd --system --shell /usr/sbin/nologin bowerbird
```

To update, run it again without `useradd`, then `sudo systemctl daemon-reload` and `sudo systemctl restart bowerbird`.

#### Name your folders and start it

The line `BindPaths=/mnt` gives Bowerbird all three folders and lets it hardlink. From one `BindPaths` line to another it copies each file. It can change only the folders named there and its own.

Run `sudo systemctl edit bowerbird` and add this. Change `1000` to the ids of the user that owns your media, which `id` prints.

```ini
[Service]
# The user and group Bowerbird runs as: the ones that own your media.
User=1000
Group=1000
# The folder that holds /mnt/films, /mnt/shows and /mnt/downloads. Bowerbird hardlinks inside
# one line.
BindPaths=/mnt
# Only to change where it listens: the unit's ExecStart, with another address. On a server on
# the internet, 127.0.0.1:7979 with an SSH tunnel, Tailscale or Cloudflare Tunnel.
# ExecStart=
# ExecStart=bowerbird --listen 127.0.0.1:7979 \
#   --config-folder /var/lib/bowerbird/config \
#   --key-folder /var/lib/bowerbird/key \
#   --cache-folder /var/cache/bowerbird
```

Then start it, now and at each boot:

```sh
sudo systemctl enable --now bowerbird
```

Bowerbird's own three folders stay when you update it or remove it:

- `/var/lib/bowerbird/config`: the database, your settings, and your passwords and API keys, encrypted. Back it up.
- `/var/cache/bowerbird`: copies of answers from other services. Safe to delete.
- `/var/lib/bowerbird/key`: the key that opens the secrets. Back it up apart from them.

</details>

<details>
<summary>Windows</summary>

There is no Windows version. Run Bowerbird in Docker: follow the Docker steps in a WSL terminal, without `:rslave`. Let Docker start with Windows, and Bowerbird starts with it.

</details>

<details>
<summary>macOS</summary>

There is no macOS version. Run Bowerbird in Docker: follow the Docker steps in Terminal, without `:rslave`. The first user of a Mac has the ids `501:20`. Let Docker open at login, and Bowerbird starts with it.

</details>

qBittorrent, Transmission (4.0 or later), Deluge (2.0 or later, with its Label plugin on) or rTorrent (0.9.8 or later, with a web server for its XML-RPC) must already run beside Bowerbird. Bowerbird must be able to write every folder you give it: its own three, each media path and each download folder. The simplest is one user that owns your media and runs the client too.

On Linux, give each media disk the option `nofail` in `/etc/fstab`. Without it, a missing disk stops the whole machine at boot. [Media disks](docs/disks.md) has the rest: new disks, USB disks and mergerfs.

Then open `http://<machine>:7979`, create your account and walk through setup.

## Setup

- If you use Radarr and Sonarr now, give their addresses and API keys in the first step.
- Bowerbird then starts in shadow: it picks releases but acts on none of them. The Compare page shows where its picks differ from theirs.
- When you are ready, press Switch to active on the Compare page and stop Radarr and Sonarr.
- Without them, press Skip there. Bowerbird is active from then on.
- A file takes its space once when Bowerbird can hardlink it: your media and the client's folder are on one filesystem, in one mount. Where it cannot, Bowerbird asks the filesystem to share the space, which ZFS, Btrfs and XFS can do within one pool or filesystem. Else it copies the file, and the file takes its space twice.
- To let Bowerbird hardlink, run the client as the same user as Bowerbird, or in the same group with umask 002, which is `UMask=0002` in a systemd unit. Change the files it already has too, with `chown` or `chmod -R g+w`.

### Adding trackers

A tracker needs an adapter, which is a script. Give your [agent](#agents) the site's address and point it at [ADD_TRACKER.md](ADD_TRACKER.md).

AnimeBytes, BHD, BTN, HDBits, Nebulance and PTP need no script, and neither does a site with Torznab, UNIT3D, NexusPHP, Arcadia or an RSS feed of your own. Add it yourself in Settings > Trackers.

## Tuning & Organizing

- The tuner, in Settings, decides which release Bowerbird picks. You set the quality and sizes you accept, and what earns extra points. The goal is the best file at a size you are happy with.
- The library organizer changes many films and shows at once. Press Organize on the Library page to change their profile, move them, lock them against upgrades or remove them. The goal is a tidy library.
- Automations, in Settings, act by themselves at a step you pick, like when a download starts or files are placed. They add or remove tags, send webhooks and mark titles for cleanup. The goal is less to do by hand.

## Agents

Claude needs an HTTPS address for Bowerbird. Tailscale or Cloudflare Tunnel can give you one. The address is open to the internet, so create your account first and use a strong password. An agent can call `/mcp` only with its own token, which it gets after you sign in to Bowerbird, pick what it may do and allow it.

[Tailscale](https://tailscale.com):

1. On the machine that runs Bowerbird, run `tailscale funnel --bg 7979`. It prints the address, `https://<machine>.<tailnet>.ts.net`.
2. In Settings > Advanced, set `public_url` to that address and save.

[Cloudflare Tunnel](https://developers.cloudflare.com/tunnel/setup/), with your own Cloudflare account and a domain on it:

1. In the Cloudflare dashboard, open Networking > Tunnels and create a tunnel. Run the commands it shows on the machine that runs Bowerbird. They install `cloudflared`, which connects out to Cloudflare, so you open no port.
2. In the tunnel's Routes, add a published application. Pick its hostname and set the Service URL to `http://localhost:7979`. The address is `https://<hostname>`.
3. In Settings > Advanced, set `public_url` to that address and save.

A quick tunnel needs no Cloudflare account. It does not suit Bowerbird: its address changes on every start, and the one you set in `public_url` and Claude stops working.

Claude mobile app:

1. On [claude.ai](https://claude.ai/customize/connectors), add a custom connector with the address `<public_url>/mcp`.
2. Sign in to Bowerbird and allow it. The connector then works in the app on your phone too.

Claude CLI:

```sh
claude mcp add --scope user --transport http bowerbird "<public_url>/mcp"
claude mcp login bowerbird
```

If you only use the CLI, you can run `tailscale serve --bg 7979` in step 1 of Tailscale instead. That address is open only to your own devices.

Your agent reads what each tool does, and how to undo it, in [the guide for agents](docs/agents.md).

## Security

- The image is built from scratch: one static binary, no shell, no package manager, no system libraries.
- Bowerbird runs as an ordinary user, not root, and with no special Linux rights.
- Few dependencies. CI refuses one with a known advisory or an unapproved license.
- Automated patching: updates are opened, tested and merged by a bot, and go out with the next daily release.
- No anonymous access: every page and every API call needs a sign-in. The one exception is a new install, where the first person to open it creates the first user. An agent gets its own token, which a signed-in person must allow.
- A token has scopes: `read`, `request`, `manage`, `delete` and `metrics`. You tick them when an agent signs in, and can change them at any time. An agent that lacks one is refused. Scopes are for tokens; every person you add can do everything.
- Sign in with a password, through OIDC, or through the proxy in front of Bowerbird: [Google IAP](docs/sign-in/google-iap.md), [Cloudflare Access](docs/sign-in/cloudflare-access.md), [Pomerium](docs/sign-in/pomerium.md) or an [AWS load balancer](docs/sign-in/aws.md).
- Bowerbird checks that a file it places is a video. It does not check the picture, subtitles and fonts inside, which your player opens. Keep Plex, Jellyfin and your other players updated.
- Secrets are encrypted before they are stored and are never shown again.
- HTTPS is built in. It is off until you give Bowerbird your certificate files, and it follows them when another tool renews them.
- The metadata relay needs no account. A call carries Bowerbird's version, a random install id and the title being looked up.
- An agent can send the project a short report about Bowerbird itself. It is told to leave out anything about you and to ask you first. Settings > Metadata shows each one, and turns this off.
- Images are signed by GitHub and come with a list of what they contain. See [how to verify one](docs/release.md#verify-an-image).
- To report a security problem, see [SECURITY.md](SECURITY.md).

## Docs

- [FAQ](https://bowerbird.sh/faq)
- [Security](https://bowerbird.sh/security)
- [How it behaves](BEHAVIORS.md)
- [Design principles](docs/design-principles.md)
- [Behavior principles](docs/behavior-principles.md)
- [Engineering principles](docs/engineering-principles.md)
- [Media disks](docs/disks.md)
- [HTTPS with Tailscale](docs/tailscale.md)
- [Metrics and alerts](docs/metrics.md)
- [Receive a webhook](docs/webhooks.md)
- [The demo library](docs/demo-library.md)
- [Report a bug or ask for a feature](CONTRIBUTING.md)

## License

[MIT](LICENSE)
