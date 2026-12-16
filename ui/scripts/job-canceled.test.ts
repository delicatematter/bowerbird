// node --test scripts/
// #1879: a Job that ended on a person's cancel, the search after finding nothing, reads
// Canceled with who canceled, in Activity and the Title's History. Another failed Job reads Failed.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { History } = await load<{ History: ComponentType<{ title: unknown }> }>("pages/TitleHistory.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE = { id: "title_lanternharbor0000", ids: {}, kind: "movie", name: "Lantern Harbor", needs_pick: false, never_upgrade: false, year: 2019 };
const CANCELED = "Lantern.Harbor.2019.1080p-GRP";
const STALLED = "Lantern.Harbor.2019.720p-GRP";
const MISSED = {
  stage: "decide",
  step: "rule chain",
  outcome: "failed",
  reason: "nothing else fits",
  detail: { name: "missed", missed: { lead: "nothing else fits", releases: 2, asked: 1, terms: [], unsearched: [], best: null } },
  happened_at: AT,
};

const job = (id: string, release: string, canceled: unknown) => ({
  canceled,
  choose_at: null,
  client_download_id: null,
  download: null,
  id,
  indexer_id: null,
  last_step: MISSED,
  needs_help: false,
  outcome: canceled ? "canceled" : "failed",
  part_ids: [],
  part_numbers: [],
  picked: false,
  placed: null,
  refusals: [{ release_name: release, reason: "download canceled", forgotten: false }],
  release_id: null,
  release_name: release,
  release_quality: null,
  release_size: null,
  replaced: [],
  stage: "decide",
  state: "failed",
  title: TITLE,
  title_id: TITLE.id,
  updated_at: AT,
  want_id: null,
});

const jobs = [job("job_canceled", CANCELED, { by: { name: "Ada", removed: false } }), job("job_stalled", STALLED, null)];

const answers = {
  feed_list: { feeds: [] },
  job_list: (args: Record<string, unknown>) =>
    args.state === "running" ? { items: [], next_offset: null, total: 0 } : { items: jobs, next_offset: null, total: jobs.length },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
  job_get: {
    job: jobs[0],
    steps: [
      {
        stage: "fetch",
        step: "refuse",
        outcome: "failed",
        reason: "download canceled",
        release_name: CANCELED,
        detail: { name: "canceled", by: "user_ada" },
        happened_at: AT,
      },
      MISSED,
    ],
  },
};

// Mutation: `jobWord` reads the first row's outcome as failed: it reads Failed.
// Mutation: `jobPhrase` leaves out `canceledByLabel`: no "by Ada".
test("Activity reads a Job ended on a cancel as Canceled by its person", async () => {
  const page = await mount(Activity, "/activity", answers);
  const heads = page.findAll((element) => element.classList.contains("job-head")).map((head) => words(head));
  assert.equal(heads.length, 2);
  assert.match(heads[0], /^CanceledLantern Harbor \(2019\) · by Ada · nothing else fits/);
  assert.match(heads[1], /^FailedLantern Harbor \(2019\) · nothing else fits/);
});

// Mutation: History's row leaves out `canceledByLabel`: the State reads Canceled alone.
test("the Title's History reads it Canceled by its person", async () => {
  const Page = () => createElement(History, { title: TITLE });
  const page = await mount(Page, `/titles/${TITLE.id}`, answers);
  const state = (release: string) => page.find(release, "code").closest("tr")?.querySelector('[data-label="State"]');
  const canceled = state(CANCELED);
  const stalled = state(STALLED);
  assert.ok(canceled && stalled);
  assert.equal(words(canceled), "Canceled · by Ada");
  assert.equal(words(stalled), "Failed?", "with its tip (#2104)");
});

// Mutation: the Job's story keeps only steps with no detail: the cancel's step is gone.
test("the canceled Job's steps show the cancel", async () => {
  const page = await mount(Activity, "/activity", answers);
  const [head] = page.findAll((element) => element.classList.contains("job-head"));
  await page.click(head);
  assert.match(words(head.closest("li") ?? head), /download canceled/);
});
