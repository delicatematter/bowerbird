// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { startInShadow } from "../src/compare-connection.ts";

const given = {
  radarr: { url: " http://radarr:7878 ", api_key: "made-up-radarr-key" },
  sonarr: { url: "", api_key: "" },
};

test("Start in Shadow on: one save of the mode and each source given, its key a Secret", () => {
  assert.deepEqual(startInShadow(true, given), {
    values: {
      "serve.mode": "shadow",
      "compare.radarr.url": "http://radarr:7878",
      "compare.radarr.api_key": "compare.radarr.api_key",
    },
    secrets: { "compare.radarr.api_key": "made-up-radarr-key" },
  });
});

test("Start in Shadow off: nothing is saved", () => {
  assert.equal(startInShadow(false, given), undefined);
});

test("Start in Shadow: an address without a key names no Secret, so the save refuses it", () => {
  const noKey = { radarr: { url: "http://radarr:7878", api_key: "" }, sonarr: { url: "", api_key: "" } };
  assert.deepEqual(startInShadow(true, noKey), {
    values: { "serve.mode": "shadow", "compare.radarr.url": "http://radarr:7878" },
    secrets: {},
  });
});
