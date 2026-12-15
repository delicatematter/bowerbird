// node --test scripts/
// #1478: a Tracker and its script read by name, not by id.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");
const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");

const ITEM = { script: "juniperbay", url: "https://juniperbay.example/" };
const AT = "2026-12-14T10:00:00Z";

const answers = {
  tracker_list: {
    scripts: [{ id: "juniperbay", name: "Juniper Bay", origin: "added", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } }],
    trackers: [{ id: "juniperbay", name: "Juniper Bay", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: { state: "none" } }],
  },
  config_list: (args: Record<string, unknown>) => ({
    kinds: [{ kind: args.kind, folder: "trackers", items: [{ id: "juniperbay", errors: [], item: args.kind === "tracker" ? ITEM : { name: "Juniper Bay" } }] }],
  }),
  feed_list: {
    feeds: [{ indexer_id: "juniperbay", has_feed: true, polled_at: AT, seen: 3, matched: 1, error: null, failing: null, unanswered_since: null, gap_open: false, gap_opened_at: null, dropped: {} }],
  },
  job_list: { items: [], next_offset: null, total: 0 },
  event_list: {
    callers: {},
    items: [
      {
        id: "e1",
        happened_at: AT,
        name: "config_applied",
        by: null,
        changes: [
          { action: "create", kind: "tracker", id: "juniperbay", item: ITEM },
          { action: "create", kind: "tracker_script", id: "juniperbay", item: {} },
        ],
      },
      { id: "e2", happened_at: AT, name: "feed_gap", indexer_id: "juniperbay" },
    ],
    next_offset: null,
    oldest_at: AT,
    total: 2,
  },
};

test("Settings > Trackers names the script by name, in its row and in Scripts", async () => {
  const page = await mount(Trackers, "/settings/trackers", answers);
  assert.equal(page.findAll((e) => e.dataset.label === "Script" && /Juniper Bay/.test(e.textContent ?? "")).length, 1);
  const script = page.findAll((e) => e.dataset.item === "tracker_script/juniperbay")[0];
  assert.match(script.textContent ?? "", /Juniper Bay/);
  assert.doesNotMatch(page.text(), /juniperbay/);
});

test("Activity names the Tracker in its Feeds and its Events", async () => {
  const page = await mount(Activity, "/activity", answers);
  assert.match(page.text(), /added Tracker Juniper Bay, added Tracker script Juniper Bay/);
  assert.match(page.text(), /Feed gap on Juniper Bay/);
  const feed = page.findAll((e) => e.tagName === "TABLE" && e.classList.contains("feeds"))[0];
  assert.match(feed.textContent ?? "", /^Juniper Bay/);
  assert.doesNotMatch(page.text(), /juniperbay/);
});

test("an id `tracker_list` lacks reads as itself", async () => {
  const { namesOf } = await load<typeof import("../src/tracker-names.tsx")>("tracker-names.tsx");
  const names = namesOf(answers.tracker_list as never);
  assert.equal(names.tracker("juniperbay"), "Juniper Bay");
  assert.equal(names.tracker("gone"), "gone");
  assert.equal(names.item("tracker_script", "juniperbay"), "Juniper Bay");
  assert.equal(names.item("profile", "juniperbay"), "juniperbay");
});
