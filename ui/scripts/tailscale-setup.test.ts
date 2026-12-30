import assert from "node:assert/strict";
import { test } from "node:test";
import { tailscaleSetup } from "../src/tailscale-setup.ts";

const given = { runsAs: "1000:100", container: true, publicUrl: "https://den.tail1234.ts.net", port: "7979" };
const value = (setup: ReturnType<typeof tailscaleSetup>, key: string) => setup.settings.find(([name]) => name === `server.${key}`)?.[1];

test("the commands hold this install's own ids", () => {
  const { folder, permit, certificate } = tailscaleSetup(given);
  assert.match(folder, /-o 1000 -g 100 /);
  assert.match(permit, /TS_PERMIT_CERT_UID=1000 /);
  assert.match(certificate, /-u '#1000' /);
});

test("in a container the folder is mounted and read there; elsewhere the server's own path is read", () => {
  const inside = tailscaleSetup(given);
  assert.equal(inside.mount, "volumes:\n  - /srv/certificates:/certificates:ro");
  assert.equal(value(inside, "custom_certificate.key_path"), "/certificates/bowerbird.key");
  const outside = tailscaleSetup({ ...given, container: false });
  assert.equal(outside.mount, undefined);
  assert.equal(value(outside, "custom_certificate.key_path"), "/srv/certificates/bowerbird.key");
});

test("the name is the address's only when Tailscale can give a certificate for it", () => {
  const named = tailscaleSetup(given);
  assert.equal(named.unnamed, false);
  assert.ok(named.certificate.endsWith(" den.tail1234.ts.net"));
  assert.equal(value(named, "public_url"), "https://den.tail1234.ts.net:7979");
  for (const publicUrl of [undefined, "", "https://media.example.com", "https://ts.net.example.com"]) {
    const unnamed = tailscaleSetup({ ...given, publicUrl });
    assert.ok(unnamed.unnamed && unnamed.certificate.endsWith(" <machine>.<tailnet>.ts.net"));
  }
  assert.equal(value(tailscaleSetup({ ...given, port: "" }), "public_url"), "https://den.tail1234.ts.net");
});
