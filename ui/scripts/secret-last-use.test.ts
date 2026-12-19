// pnpm test
// #2662: Advanced shows each Secret's Last used and By; one never used shows nothing in both.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, isBin, load, mount, words } from "./page.ts";

after(done);

const { Secrets } = await load<{ Secrets: ComponentType }>("pages/Secrets.tsx");

test("Advanced shows Last used and By, empty for a Secret never used", async () => {
  const page = await mount(() => createElement(Secrets), "/settings/advanced", {
    secret_list: {
      secrets: [
        { name: "auth.session_signing_key", set: true, used_by: [{ by: "session" }], last_use: { at: "2026-12-18T10:00:00Z", by: "session" } },
        { name: "tmdb.api_key", set: true, used_by: [{ by: "settings", field: "tmdb.api_key" }], last_use: { at: "2026-12-18T10:00:00Z", by: "tmdb" } },
        { name: "tracker.two.access.password", set: true, used_by: [{ by: "tracker", id: "two", field: "site.access.password" }], last_use: { at: "2026-12-18T10:00:00Z", by: "tracker", id: "two" } },
        { name: "jellyfin_sink.den.api_key", set: true, used_by: [{ by: "jellyfin_sink", id: "den", field: "api_key" }], last_use: { at: "2026-12-18T10:00:00Z", by: "jellyfin_sink", id: "den" } },
        { name: "spare", set: true, used_by: [] },
      ],
    },
    adapter_list: { adapters: [] },
    tracker_list: { trackers: [{ id: "two", name: "Quiet Archive" }] },
    config_list: { kinds: [] },
  });
  const heads = page.findAll((element) => element.tagName === "TH").map(words);
  assert.deepEqual(heads, ["Name", "State", "Last used", "By", ""]);
  const row = (name: string) => {
    const cells = page.findAll((element) => element.tagName === "TR" && words(element).startsWith(name))[0]?.children;
    assert.ok(cells, name);
    return { used: cells[2], by: words(cells[3]) };
  };
  const key = row("auth.session_signing_key");
  assert.equal(key.used.querySelector("time")?.getAttribute("datetime"), "2026-12-18T10:00:00Z");
  assert.equal(key.by, "Sessions");
  assert.equal(row("tmdb.api_key").by, "TMDB");
  assert.equal(row("tracker.two.access.password").by, "Tracker Quiet Archive");
  assert.equal(row("jellyfin_sink.den.api_key").by, "Jellyfin server den");
  const spare = row("spare");
  assert.equal(words(spare.used), "");
  assert.equal(spare.by, "");
});

// #2823. Mutation: RemoveSecret draws a text Remove… button again: this fails.
test("an unused Secret's row removes with the bin", async () => {
  const page = await mount(() => createElement(Secrets), "/settings/advanced", {
    secret_list: { secrets: [{ name: "spare", set: true, used_by: [] }] },
    adapter_list: { adapters: [] },
    tracker_list: { trackers: [] },
    config_list: { kinds: [] },
  });
  const bin = page.find("Remove spare", "button");
  assert.ok(isBin(bin), "the bin");
});
