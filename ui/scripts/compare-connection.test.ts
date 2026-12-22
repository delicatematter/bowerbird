// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { connectionsSave } from "../src/compare-connection.ts";

const none = { url: "", api_key: "" };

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
