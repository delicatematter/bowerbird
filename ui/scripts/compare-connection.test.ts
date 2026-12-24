// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { connectionTyped, connectionsSave, keptConnection, urlShown } from "../src/compare-connection.ts";

const none = { url: "", api_key: "" };

test("a kept connection is its address and whether its key is set, never the key", () => {
  const values = { compare: { radarr: { url: "http://radarr:7878", api_key: "their-key" }, sonarr: { url: "http://sonarr:8989", api_key: "gone" } } };
  const secrets = [{ name: "their-key", set: true }, { name: "gone", set: false }];
  assert.deepEqual(keptConnection(values, secrets, "radarr"), { url: "http://radarr:7878", keyName: "their-key", keySet: true });
  assert.deepEqual(keptConnection(values, secrets, "sonarr"), { url: "http://sonarr:8989", keyName: "gone", keySet: false });
  assert.equal(keptConnection({ compare: { radarr: {} } }, secrets, "radarr"), undefined);
});

test("setup shows the kept address until another is typed, and what is taken back is not saved", () => {
  const kept = { url: "http://radarr:7878", keyName: "k", keySet: true };
  const type = (key: "url" | "api_key", value: string, from = { typed: none, edited: false }) => connectionTyped(from.typed, kept, from.edited, key, value);
  const shown = ({ typed, edited }: ReturnType<typeof type>) => urlShown(typed, kept, edited);
  assert.equal(urlShown(none, kept, false), kept.url);
  assert.equal(urlShown(none, undefined, false), "", "nothing kept");
  assert.equal(shown(type("url", "http://other:7878")), "http://other:7878");
  assert.equal(shown(type("url", "")), "", "emptied");
  assert.deepEqual(type("api_key", "new").typed, { url: kept.url, api_key: "new" }, "a new key goes with the kept address");
  assert.deepEqual(type("api_key", "", type("api_key", "new")).typed, none, "taken back, so nothing is saved");
  assert.deepEqual(type("url", kept.url, type("url", "")), { typed: none, edited: false }, "typed again as it was");
});

test("setup's connections: one save of each source given, its key a Secret, and no mode", () => {
  assert.deepEqual(connectionsSave({ radarr: { url: " http://radarr:7878 ", api_key: "made-up-radarr-key" }, sonarr: none }), {
    values: {
      "compare.radarr.url": "http://radarr:7878",
      "compare.radarr.api_key": "compare.radarr.api_key",
    },
    secrets: { "compare.radarr.api_key": "made-up-radarr-key" },
  });
});

test("setup's connections: no address given saves nothing", () => {
  assert.equal(connectionsSave({ radarr: none, sonarr: none }), undefined);
});

test("setup's connections: an address without a key names no Secret, so the save refuses it", () => {
  assert.deepEqual(connectionsSave({ radarr: { url: "http://radarr:7878", api_key: "" }, sonarr: none }), {
    values: { "compare.radarr.url": "http://radarr:7878" },
    secrets: {},
  });
});
