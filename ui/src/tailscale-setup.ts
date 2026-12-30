// The steps of Set up with Tailscale, filled in for this install. Evidence for each: docs/tailscale.md.

export const PLACEHOLDER = "<machine>.<tailnet>.ts.net";
const ON_THE_SERVER = "/srv/certificates";
const IN_THE_CONTAINER = "/certificates";

/** The machine's name in `server.public_url`. Tailscale gives certificates for its own names only. */
function machineIn(publicUrl: unknown): string {
  if (typeof publicUrl !== "string" || !URL.canParse(publicUrl)) return PLACEHOLDER;
  const { hostname } = new URL(publicUrl);
  return hostname.endsWith(".ts.net") ? hostname : PLACEHOLDER;
}

/** `runsAs` is `user:group`; `port` is the one this page was opened at, empty for the usual one. */
export function tailscaleSetup({ runsAs, container, publicUrl, port }: { runsAs: string; container: boolean; publicUrl: unknown; port: string }) {
  const [user, group] = runsAs.split(":");
  const machine = machineIn(publicUrl);
  const read = container ? IN_THE_CONTAINER : ON_THE_SERVER;
  return {
    /** The commands name no real machine yet. */
    unnamed: machine === PLACEHOLDER,
    folder: `sudo install -d -o ${user} -g ${group} ${ON_THE_SERVER}`,
    /** Only in a container; elsewhere Bowerbird reads the server's own path. */
    mount: container ? `volumes:\n  - ${ON_THE_SERVER}:${IN_THE_CONTAINER}:ro` : undefined,
    permit: `echo TS_PERMIT_CERT_UID=${user} | sudo tee -a /etc/default/tailscaled && sudo systemctl restart tailscaled`,
    certificate: `sudo -u '#${user}' tailscale cert --cert-file ${ON_THE_SERVER}/bowerbird.crt --key-file ${ON_THE_SERVER}/bowerbird.key ${machine}`,
    settings: [
      ["server.public_url", `https://${machine}${port && `:${port}`}`],
      ["server.custom_certificate.enabled", "On"],
      ["server.custom_certificate.certificate_path", `${read}/bowerbird.crt`],
      ["server.custom_certificate.key_path", `${read}/bowerbird.key`],
    ],
  };
}
