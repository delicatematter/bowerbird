// pnpm test
// #1523: a Tracker is switched off and on from its row, keeping the rest of its item.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount } from "./page.ts";

after(done);

const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");

const SITE = { url: "https://lanternhall.example/", access: { api_key: "tracker.lanternhall.access.api_key" } };
const ITEM = { adapter: "lanternhall", site: SITE };

const answers = (item: object) => ({
  adapter_list: { adapters: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } }] },
  tracker_list: {
    trackers: [{ id: "lanternhall", name: "Lantern Hall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, signed_in: false }],
  },
  config_list: (args: Record<string, unknown>) => ({
    kinds: [{ kind: args.kind, folder: "trackers", items: args.kind === "tracker" ? [{ id: "lanternhall", errors: [], item }] : [] }],
  }),
  feed_list: { feeds: [] },
  settings_save: { errors: [] },
});

const saved = () => calls.filter((call) => call.name === "settings_save").map((call) => call.args.config);

test("an on Tracker's row switches it off, its item kept whole", async () => {
  const page = await mount(Trackers, "/settings/trackers", answers(ITEM));
  assert.match(page.text(), /1 of 1 on/);
  const on = page.find("Lantern Hall on", "button");
  assert.equal(on.getAttribute("aria-checked"), "true");
  await page.click(on);
  assert.deepEqual(saved(), [[{ kind: "tracker", id: "lanternhall", item: { ...ITEM, site: { ...SITE, on: false } } }]]);
});

test("an off Tracker reads Off and its row switches it on", async () => {
  const page = await mount(Trackers, "/settings/trackers", answers({ ...ITEM, site: { ...SITE, on: false } }));
  assert.match(page.text(), /0 of 1 on/);
  assert.ok(page.find("Off"));
  const on = page.find("Lantern Hall on", "button");
  assert.equal(on.getAttribute("aria-checked"), "false");
  await page.click(on);
  assert.deepEqual(saved(), [[{ kind: "tracker", id: "lanternhall", item: { ...ITEM, site: { ...SITE, on: true } } }]]);
});
