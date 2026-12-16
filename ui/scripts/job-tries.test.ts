// node --test scripts/
// #1867: a Job that placed a Release it once refused, its Refusal forgotten, lists only what
// still refuses, and the Title's History shows its tries as Activity does.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { History } = await load<{ History: ComponentType<{ title: unknown }> }>("pages/TitleHistory.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE = { id: "title_lanternharbor0000", ids: {}, kind: "movie", name: "Lantern Harbor", needs_pick: false, never_upgrade: false, year: 2019 };
const FIRST = "Lantern.Harbor.2019.1080p-GRP";
const SECOND = "Lantern.Harbor.2019.720p-GRP";

const placed = {
  choose_at: null,
  client_download_id: null,
  download: null,
  id: "job_placed",
  indexer_id: null,
  last_step: null,
  needs_help: false,
  part_ids: [],
  part_numbers: [],
  picked: false,
  placed: "held",
  refusals: [
    { release_name: FIRST, reason: "download canceled", forgotten: true },
    { release_name: SECOND, reason: "download canceled", forgotten: false },
  ],
  release_id: "release_1",
  release_name: FIRST,
  release_quality: null,
  release_size: null,
  replaced: [],
  stage: "place",
  state: "succeeded",
  title: TITLE,
  title_id: TITLE.id,
  updated_at: AT,
  want_id: null,
};

const answers = {
  feed_list: { feeds: [] },
  job_list: (args: Record<string, unknown>) =>
    args.state === "running" ? { items: [], next_offset: null, total: 0 } : { items: [placed], next_offset: null, total: 1 },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
};

// Mutation: `Refusals` lists forgotten ones too: the placed Release reads under Refused.
test("Activity lists only the Refusals not forgotten, and the try that placed", async () => {
  const page = await mount(Activity, "/activity", answers);
  const refused = page.find("Refused", "th").closest("table");
  assert.ok(refused);
  const rows = [...refused.querySelectorAll("tbody code")].map((code) => code.textContent);
  assert.deepEqual(rows, [SECOND]);
  assert.match(page.text(), /try 3/);
});

// Mutation: History's row leaves out `triesLabel`: no try count.
test("the Title's History shows a Job's tries", async () => {
  const Page = () => createElement(History, { title: TITLE });
  const page = await mount(Page, `/titles/${TITLE.id}`, answers);
  const state = page.find(FIRST, "code").closest("tr")?.querySelector('[data-label="State"]');
  assert.ok(state);
  assert.match(words(state), / · try 3$/);
});
