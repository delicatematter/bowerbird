// node --test scripts/
// #1908: a Job whose Part a person's pick took reads Taken over with who picked and the Release
// that took it, in Activity and the Title's History; never Canceled, never a Job id.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { History } = await load<{ History: ComponentType<{ title: unknown }> }>("pages/TitleHistory.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE = { id: "title_lanternharbor0000", ids: {}, kind: "movie", name: "Lantern Harbor", needs_pick: false, never_upgrade: false, year: 2019 };
const PICKED = "Lantern.Harbor.2019.2160p.WEB-DL-GRP";
const PICK_JOB = "job_0VdiYHxQU2XywSZjA";

const job = (id: string, takenOver: unknown) => ({
  canceled: null,
  choose_at: null,
  client_download_id: null,
  download: null,
  id,
  indexer_id: null,
  last_step: {
    stage: "decide",
    step: "step aside",
    outcome: "ok",
    reason: "a pick takes the film",
    release_name: PICKED,
    detail: { name: "taken_over", job_id: PICK_JOB, by: "user_ada" },
    happened_at: AT,
  },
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
  replaced: [],
  stage: "decide",
  state: "canceled",
  taken_over: takenOver,
  title: TITLE,
  title_id: TITLE.id,
  updated_at: AT,
  want_id: null,
});

const jobs = [
  job("job_byada", { job_id: PICK_JOB, picked: true, by: { name: "Ada", removed: false } }),
  job("job_byanyone", { job_id: PICK_JOB, picked: true, by: null }),
];

const answers = {
  feed_list: { feeds: [] },
  job_list: (args: Record<string, unknown>) =>
    args.state === "running" ? { items: [], next_offset: null, total: 0 } : { items: jobs, next_offset: null, total: jobs.length },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
};

// Mutation: `jobWord` leaves out `taken_over`: the rows read Canceled.
// Mutation: `jobPhrase` leaves out `takenOverLabel`: no "by Ada's pick".
// Mutation: the head names `job.release_name` alone: the pick's Release is gone.
test("Activity reads a Job a pick took as Taken over, with who picked and the Release", async () => {
  const page = await mount(Activity, "/activity", answers);
  const heads = page.findAll((element) => element.classList.contains("job-head")).map((head) => words(head));
  assert.equal(heads.length, 2);
  assert.match(heads[0], new RegExp(`^Taken overLantern Harbor \\(2019\\) · by Ada's pick${PICKED.replace(/\./g, "\\.")}`));
  assert.match(heads[1], /^Taken overLantern Harbor \(2019\) · by a pick/);
  assert.doesNotMatch(page.text(), /job_/);
});

// Mutation: History's row leaves out `takenOverLabel`: the State reads Taken over alone.
test("the Title's History reads it Taken over by its person's pick", async () => {
  const Page = () => createElement(History, { title: TITLE });
  const page = await mount(Page, `/titles/${TITLE.id}`, answers);
  const states = page.findAll((element) => element.dataset.label === "State").map(words);
  assert.deepEqual(states, ["Taken over · by Ada's pick", "Taken over · by a pick"]);
  const releases = page.findAll((element) => element.dataset.label === "Release").map(words);
  assert.deepEqual(releases, [PICKED, PICKED]);
  assert.doesNotMatch(page.text(), /job_/);
});
