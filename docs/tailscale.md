# HTTPS with Tailscale

Tailscale can give Bowerbird a real certificate for its name on your tailnet, such as `bowerbird.tail1234.ts.net`. Settings > Advanced > HTTPS > **Set up with Tailscale** shows the steps below with your own ids and name filled in.

## Which way to pick

- **Tailscale serves HTTPS.** Run `sudo tailscale serve --bg 7979` on the server. It needs no files and renews itself. Set `server.public_url` to `https://<name>`, with no port, and leave `server.custom_certificate.enabled` off.
- **Bowerbird serves HTTPS.** Tailscale writes a certificate and a key, and Bowerbird reads them. Pick this when Bowerbird itself must answer HTTPS on its own port. The rest of this page is about it.

## Turn on HTTPS in Tailscale

On the [DNS page](https://login.tailscale.com/admin/dns), turn on MagicDNS and HTTPS certificates. The machine's name then stands in a public list of certificates, so choose a name you do not mind others reading.

In every command below, `1000` is the user and group Bowerbird runs as, and `bowerbird.tail1234.ts.net` is the machine's name.

## Docker

1. Make a folder that Bowerbird's user owns:

   ```sh
   sudo install -d -o 1000 -g 1000 /srv/certificates
   ```

2. Mount it in `compose.yaml`, then run `docker compose up -d`:

   ```yaml
   volumes:
     - /srv/certificates:/certificates:ro
   ```

   For `docker run`, add `-v /srv/certificates:/certificates:ro`. Mount the folder, never the two files: a mounted file stays the old one after a renewal.

3. Let that user get certificates. This restarts Tailscale, so an SSH session over Tailscale drops:

   ```sh
   echo TS_PERMIT_CERT_UID=1000 | sudo tee -a /etc/default/tailscaled && sudo systemctl restart tailscaled
   ```

4. Get the certificate as that user:

   ```sh
   sudo -u '#1000' tailscale cert \
     --cert-file /srv/certificates/bowerbird.crt \
     --key-file /srv/certificates/bowerbird.key \
     bowerbird.tail1234.ts.net
   ```

Only the user that ran `tailscale cert` can read the key. Run as root, it writes a key Bowerbird cannot read, and a renewal does so again after a `chown`.

## Linux service

The same steps without the mount. Bowerbird reads `/srv/certificates` itself. A folder under `/home` does not work: the service cannot see it. Use the ids from `id bowerbird`, or the ones you set in `systemctl edit bowerbird`.

## Tailscale in a sidecar

Tailscale runs in a container beside Bowerbird. A third container gets the certificate as Bowerbird's user, through Tailscale's socket.

```sh
mkdir certificates tailscale
sudo chown 1000:1000 certificates
```

Then `compose.yaml`. The Bowerbird service keeps its other lines from the [README](../README.md#install), without `ports`:

```yaml
services:
  tailscale:
    image: tailscale/tailscale:latest
    hostname: bowerbird
    restart: unless-stopped
    environment:
      # Only for the first start. From the Keys page of Tailscale.
      TS_AUTHKEY: ${TS_AUTHKEY}
      TS_STATE_DIR: /var/lib/tailscale
      TS_SOCKET: /socket/tailscaled.sock
      # Bowerbird's user may get certificates.
      TS_PERMIT_CERT_UID: "1000"
    volumes:
      - ./tailscale:/var/lib/tailscale
      - socket:/socket

  certificate:
    image: tailscale/tailscale:latest
    user: "1000:1000"
    restart: unless-stopped
    entrypoint: ["/bin/sh", "-c"]
    # Once a day; after a failure, again in 10 minutes.
    command:
      - |
        while :; do
          tailscale --socket /socket/tailscaled.sock cert \
            --cert-file /certificates/bowerbird.crt \
            --key-file /certificates/bowerbird.key \
            bowerbird.tail1234.ts.net && sleep 86400 || sleep 600
        done
    volumes:
      - ./certificates:/certificates
      - socket:/socket

  bowerbird:
    network_mode: service:tailscale
    volumes:
      - ./certificates:/certificates:ro

volumes:
  socket:
```

In a Kubernetes pod the three containers are the same, with an `emptyDir` for the socket and one for the certificate.

## Kubernetes operator

The [Tailscale operator](https://tailscale.com/kb/1236/kubernetes-operator) gets, renews and serves the certificate, so there is nothing to mount. Leave `server.custom_certificate.enabled` off, and set `server.public_url` to `https://bowerbird.tail1234.ts.net`, with no port.

```yaml
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  name: bowerbird
spec:
  ingressClassName: tailscale
  defaultBackend:
    service:
      name: bowerbird
      port:
        number: 7979
  tls:
    - hosts: [bowerbird]
```

## Settings

In Settings > Advanced, from the top:

| Setting | In a container | Linux service |
|---|---|---|
| `server.public_url` | `https://bowerbird.tail1234.ts.net:7979` | the same |
| `server.custom_certificate.enabled` | On | On |
| `server.custom_certificate.certificate_path` | `/certificates/bowerbird.crt` | `/srv/certificates/bowerbird.crt` |
| `server.custom_certificate.key_path` | `/certificates/bowerbird.key` | `/srv/certificates/bowerbird.key` |

Pick the two files with Browse, which lists only files Bowerbird may read. The save is refused, with the reason at the setting, when the files cannot be served.

## Renew it

The certificate lasts 90 days. Run step 4 once a day. Tailscale renews when it is time, and leaves the files alone until then. Bowerbird uses the new files within a minute. The sidecar above does this already.

With systemd, make `/etc/systemd/system/bowerbird-certificate.service`:

```ini
[Service]
Type=oneshot
User=1000
Group=1000
ExecStart=tailscale cert --cert-file /srv/certificates/bowerbird.crt --key-file /srv/certificates/bowerbird.key bowerbird.tail1234.ts.net
```

and `/etc/systemd/system/bowerbird-certificate.timer`:

```ini
[Timer]
OnCalendar=daily
Persistent=true

[Install]
WantedBy=timers.target
```

Then run `sudo systemctl daemon-reload && sudo systemctl enable --now bowerbird-certificate.timer`.

With cron, put one line in `/etc/cron.d/bowerbird-certificate`:

```
0 4 * * * root sudo -u '#1000' tailscale cert --cert-file /srv/certificates/bowerbird.crt --key-file /srv/certificates/bowerbird.key bowerbird.tail1234.ts.net
```

## When it fails

| What you see | What to do |
|---|---|
| Browse does not list the key | Another user owns it. Delete both files, then run step 4 as Bowerbird's user |
| Does not cover the name | `server.public_url` has another name than the certificate. Use the whole `.ts.net` name |
| `tailscale cert` says access denied | `TS_PERMIT_CERT_UID` is not Bowerbird's user id, or Tailscale was not restarted |
| `sudo` says unknown user | No account on the server has that id. Use the systemd timer, which needs none |
| Too many requests | Let's Encrypt, which Tailscale asks, limits certificates for one name. Wait, and keep the files between tries |
