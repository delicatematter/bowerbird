// pnpm check
// BEHAVIORS.md 3.44: a Prowlarr is connected and removed as one.
import assert from "node:assert/strict";
import { test } from "node:test";
import { draftSetting } from "../src/draft.ts";
import { PICKED_PROWLARR, PROWLARR_REMOVED, prowlarrUrl, throughProwlarr } from "../src/prowlarr.ts";
import { newTrackerId } from "../src/tracker-add.ts";

test("only a stored address is a connection, so the add form offers Prowlarr again once it is removed", () => {
  assert.equal(prowlarrUrl({ prowlarr: { url: "http://127.0.0.1:9696", api_key: "prowlarr.api_key" } }), "http://127.0.0.1:9696");
  const removed = PROWLARR_REMOVED.values as Record<string, unknown>;
  for (const values of [{}, { prowlarr: { url: "" } }, { prowlarr: { url: removed["prowlarr.url"] } }]) assert.equal(prowlarrUrl(values), undefined);
});

test("removing it names no key, or its Secret would stay with no address and refuse the save", () => {
  assert.deepEqual(PROWLARR_REMOVED.values, { "prowlarr.url": null, "prowlarr.api_key": null });
});

test("another pick after Prowlarr leaves nothing of it in the save", () => {
  const typed = draftSetting({}, "prowlarr.url", "http://127.0.0.1:9696", undefined);
  assert.deepEqual(draftSetting(typed, "prowlarr.url", undefined, undefined), {});
  assert.notEqual(newTrackerId("Prowlarr", "torznab", []), PICKED_PROWLARR);
});

test("a Tracker on the same Adapter set up by hand is not Prowlarr's", () => {
  assert.equal(throughProwlarr({ adapter: "torznab", prowlarr: 3 }), true);
  assert.equal(throughProwlarr({ adapter: "torznab" }), false);
});
