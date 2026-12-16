// node --test scripts/
// #1827, BEHAVIORS.md 1.15: Activity's ended Jobs stop loading where the server says the list
// ends, even when a Job started meanwhile leaves the counts one apart.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, settle } from "./page.ts";

after(done);

/** Stands in for the browser's: the end of every list is in view, as a new observer reports at once. */
class FakeObserver {
  readonly callback: (entries: { isIntersecting: boolean }[]) => void;
  live = true;
  constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
    this.callback = callback;
  }
  observe() {
    queueMicrotask(() => this.live && this.callback([{ isIntersecting: true }]));
  }
  disconnect() {
    this.live = false;
  }
}
Object.assign(globalThis, { IntersectionObserver: FakeObserver });

// Answers arrive a moment later, as over a network: an instant one folds the ask and its
// answer into one draw, and a loop of asks never shows.
const answered = globalThis.fetch;
globalThis.fetch = (async (...args: Parameters<typeof fetch>) => {
  await new Promise((later) => setTimeout(later, 2));
  return answered(...args);
}) as typeof fetch;

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");

const TITLE = { id: "title_lanternharbor0000", ids: {}, kind: "movie", name: "Lantern Harbor", needs_pick: false, never_upgrade: false, year: 2019 };

const job = (n: number) => ({
  choose_at: null,
  client_download_id: null,
  download: null,
  id: `job_${n}`,
  indexer_id: null,
  last_step: null,
  needs_help: false,
  part_ids: [],
  part_numbers: [],
  picked: false,
  placed: null,
  refusals: [],
  release_id: null,
  release_name: null,
  release_quality: null,
  release_size: null,
  stage: "place",
  state: "succeeded",
  title: TITLE,
  updated_at: "2026-12-14T10:00:00Z",
  want_id: null,
});

/** 41 ended Jobs counted, but the older page is empty: one Job was skipped by a shifted offset. */
const answers = {
  feed_list: { feeds: [] },
  job_list: (args: Record<string, unknown>) => {
    if (args.state === "running") return { items: [], next_offset: null, total: 0 };
    if (Number(args.offset ?? 0) === 0) {
      return { items: Array.from({ length: 40 }, (_, n) => job(n)), next_offset: 40, total: 41 };
    }
    return { items: [], next_offset: null, total: 41 };
  },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
};

test("an empty older page of Jobs ends the list though the counts differ", async () => {
  await mount(Activity, "/activity", answers);
  for (let round = 0; round < 30; round++) await settle();
  const older = () => calls.filter((call) => call.name === "job_list" && Number(call.args.offset ?? 0) > 0).length;
  assert.equal(older(), 1, "one older page read");
  for (let round = 0; round < 30; round++) await settle();
  assert.equal(older(), 1, "nothing more asked for");
});
