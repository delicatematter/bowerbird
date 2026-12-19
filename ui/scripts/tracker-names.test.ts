// pnpm test
// #1478: a Tracker and its Adapter read by name, not by id.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");
const { TrackersAndAdapters: Adapters } = await load<{ TrackersAndAdapters: ComponentType }>("pages/Adapters.tsx");
const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");
const { ReleasePicker } = await load<{ ReleasePicker: ComponentType<{ list: unknown; onPick: (name: string) => void }> }>("release-picker.tsx");

const ITEM = { adapter: "juniperbay", site: { url: "https://juniperbay.example/" } };
const AT = "2026-12-14T10:00:00Z";

const answers = {
  adapter_list: { adapters: [{ id: "juniperbay", name: "Juniper Bay", origin: "added", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 }, used_by: ["juniperbay"], used_for: [], check: { passes: true, total: 0 }, built_in_changed: false }] },
  tracker_list: {
    trackers: [{ id: "juniperbay", name: "Juniper Bay", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: { state: "none" } }],
  },
  config_list: (args: Record<string, unknown>) => ({
    kinds: [{ kind: args.kind, folder: "trackers", items: [{ id: "juniperbay", errors: [], item: args.kind === "tracker" ? ITEM : { name: "Juniper Bay" } }] }],
  }),
  feed_list: {
    feeds: [{ indexer_id: "juniperbay", has_feed: true, polled_at: AT, worked_at: AT, seen: 3, matched: 1, error: null, failing: null, unanswered_since: null, gap_open: false, gap_opened_at: null, dropped: {} }],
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
          { action: "create", kind: "tracker", id: "juniperbay", item: ITEM, changed: [] },
          { action: "create", kind: "adapter", id: "juniperbay", item: {}, changed: [] },
        ],
      },
      { id: "e2", happened_at: AT, name: "feed_gap", indexer_id: "juniperbay" },
    ],
    next_offset: null,
    oldest_at: AT,
    total: 2,
  },
};

test("Settings > Trackers names the Adapter by name in its row", async () => {
  const page = await mount(Trackers, "/settings/trackers", answers);
  assert.equal(page.findAll((e) => e.dataset.label === "Adapter" && /Juniper Bay/.test(e.textContent ?? "")).length, 1);
  assert.doesNotMatch(page.text(), /juniperbay/);
});

test("The Adapters on Settings > Trackers name the Adapter and the Tracker using it by name", async () => {
  const page = await mount(Adapters, "/settings/trackers", answers);
  const adapter = page.findAll((e) => e.dataset.item === "adapter/juniperbay")[0];
  assert.match(adapter.textContent ?? "", /^Juniper BayAdded.*Juniper Bay/);
  assert.doesNotMatch(page.text(), /juniperbay/);
});

test("Activity names the Tracker in its Feeds and its Events", async () => {
  const page = await mount(Activity, "/activity", answers);
  assert.match(page.text(), /added Tracker Juniper Bay · added Adapter Juniper Bay/);
  assert.match(page.text(), /Feed gap on Juniper Bay/);
  const feed = page.findAll((e) => e.tagName === "TABLE" && e.classList.contains("feeds"))[0];
  assert.match(feed.textContent ?? "", /^Juniper Bay/);
  assert.doesNotMatch(page.text(), /juniperbay/);
});

// #2006: the last read sat across an empty column from the name; #2459: a set-width state wrapped beside an empty
// notes column. Mutations: the name's width dropped to null in `FEED_COLUMNS`; a third column back.
test("Activity's Feed row reads its state beside the name, in the free column", async () => {
  const page = await mount(Activity, "/activity", answers);
  const feed = page.findAll((e) => e.tagName === "TABLE" && e.classList.contains("feeds"))[0] as HTMLTableElement;
  const widths = [...feed.querySelectorAll("col")].map((col) => col.style.width);
  assert.equal(widths.length, 2, "name and state");
  assert.ok(widths[0] && !widths[1], "the name has a set width, the state the rest");
  assert.match(feed.rows[0].cells[1].textContent ?? "", /^\s*Read /);
});

test("an id `tracker_list` lacks reads as itself", async () => {
  const { namesOf } = await load<typeof import("../src/tracker-names.tsx")>("tracker-names.tsx");
  const names = namesOf(answers.tracker_list as never, answers.adapter_list as never);
  assert.equal(names.tracker("juniperbay"), "Juniper Bay");
  assert.equal(names.tracker("gone"), "gone");
  assert.equal(names.item("adapter", "juniperbay"), "Juniper Bay");
  assert.equal(names.item("profile", "juniperbay"), "juniperbay");
});

// #1654: two more places that drew the id.
const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

test("a Tracker's page asks to remove it by its name", async () => {
  const item = { adapter: "lanternhall", site: { url: "https://lanternhall.example/" } };
  const page = await mount(() => createElement(TrackerPage, { id: "lanternhall" }), "/settings/trackers/lanternhall", {
    adapter_list: { adapters: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } }] },
    tracker_list: {
      trackers: [
        {
          id: "lanternhall", name: "Lantern Hall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "sign_in_held",
          sign_in_hold: { message: "the site refused the password", since: AT, why: "refused" },
        },
      ],
    },
    config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "lanternhall", errors: [], item }] }] },
    config_schema: { fields: { tracker: [field("site", "group", { required: true, fields: [field("site.url", "text", { required: true })] })] }, kinds: {} },
    feed_list: { feeds: [] },
    media_path_list: { media_paths: [], tags: [] },
  });
  assert.match(page.text(), /Lantern Hall/, "its title is the name");
  assert.equal(page.findAll((e) => e.getAttribute("aria-label") === "Clear Lantern Hall's hold").length, 1);
  await page.click(page.find("Remove Lantern Hall", "button"));
  assert.match(page.text(), /Remove Lantern Hall\?/);
  assert.doesNotMatch(page.text(), /lanternhall/);
});

test("Pick Release names a Tracker whose search failed by its name", async () => {
  const tracker_list = {
    trackers: [
      { id: "juniperbay", name: "Juniper Bay", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" },
      { id: "mossgate", name: "Moss Gate", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" },
    ],
  };
  const list = {
    out: true,
    releases: [
      {
        best: true, held: false, indexer_id: "juniperbay", name: "Made.Up.Film.2019.1080p.WEB-DL-X", pickable: true,
        quality: { resolution: "1080p", source: "webdl", modifier: null }, ruled_out: null, seeders: 9, size: "4GB",
      },
    ],
    unsearched: ["mossgate"],
  };
  const page = await mount(() => createElement(ReleasePicker, { list, onPick: () => {} }), "/wants/w1", { tracker_list });
  assert.match(page.text(), /Juniper Bay/);
  assert.match(page.text(), /Search failed: Moss Gate/);
});
