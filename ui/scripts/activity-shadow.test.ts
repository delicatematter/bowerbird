// node --test scripts/
// #1536: Activity's line for a Shadow choice says Shadow chose, not a person's Picked.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE = { id: "title_lanternharbor0000", ids: {}, kind: "movie", name: "Lantern Harbor", needs_pick: false, never_upgrade: false, year: 2019 };

const answers = {
  feed_list: { feeds: [] },
  job_list: { items: [], next_offset: null, total: 0 },
  event_list: {
    callers: {},
    items: [
      {
        id: "e1",
        happened_at: AT,
        name: "release_shadowed",
        by: null,
        indexer_id: "juniperbay",
        job_id: "job_1",
        level_name: null,
        parts: [],
        quality: {},
        release_id: "release_1",
        release_name: "Lantern.Harbor.2019.1080p",
        replaces: null,
        size: null,
        title: TITLE,
        want_id: null,
      },
    ],
    next_offset: null,
    oldest_at: AT,
    total: 1,
  },
};

test("a Shadow choice reads Shadow chose, never Picked", async () => {
  const page = await mount(Activity, "/activity", answers);
  assert.match(page.text(), /Shadow chose Lantern\.Harbor\.2019\.1080p for Lantern Harbor/);
  assert.doesNotMatch(page.text(), /Picked/);
});
