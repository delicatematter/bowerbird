// node --test scripts/
// #2104: a search that took nothing reads Nothing found in Activity and History, a Want that
// still looks reads Nothing found yet, and Failed is only for the unexpected. Each page reads
// the served `outcome`.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { History } = await load<{ History: ComponentType<{ title: unknown }> }>("pages/TitleHistory.tsx");
const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");

const AT = "2026-12-14T10:00:00Z";
const at = (seconds: number) => new Date(Date.now() + seconds * 1000).toISOString();
const TITLE = { id: "title_lanternfield00000", ids: {}, kind: "film", name: "Lantern Field", needs_pick: false, never_upgrade: false, year: 2019 };

const missed = (lead: string, outcome: string) => ({
  stage: "decide",
  step: "choose",
  outcome: "failed",
  reason: lead,
  detail: { name: "missed", missed: { lead, outcome } },
  happened_at: AT,
});

const job = (id: string, outcome: string, lead: string) => ({
  canceled: null,
  choose_at: null,
  client_download_id: null,
  download: null,
  id,
  indexer_id: null,
  last_step: missed(lead, outcome),
  needs_help: false,
  outcome,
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
  state: "failed",
  title: TITLE,
  title_id: TITLE.id,
  updated_at: AT,
  want_id: null,
});

const jobs = [
  job("job_nothingfound000000", "nothing_found", "Nothing found"),
  job("job_trackerdown0000000", "failed", "not searched: north"),
  job("job_nonefit00000000000", "none_fit", "3 fit no level"),
];

const answers = {
  feed_list: { feeds: [] },
  job_list: (args: Record<string, unknown>) =>
    args.state === "running" ? { items: [], next_offset: null, total: 0 } : { items: jobs, next_offset: null, total: jobs.length },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
};

// Mutation: `jobWord` leaving out `outcome`: every row reads Failed.
// Mutation: `endedReason` keeping a nothing-found lead: the first row says Nothing found twice.
test("Activity reads a search that took nothing as Nothing found, not Failed", async () => {
  const page = await mount(Activity, "/activity", answers);
  const heads = page.findAll((element) => element.classList.contains("job-head")).map((head) => words(head));
  assert.equal(heads.length, 3);
  assert.match(heads[0], /^Nothing foundLantern Field \(2019\)(?! ·)/);
  assert.match(heads[1], /^FailedLantern Field \(2019\) · not searched: north/);
  assert.match(heads[2], /^None fitsLantern Field \(2019\) · 3 fit no level/);
});

// Mutation: History's row reading `job.state` for its word: every row reads Failed.
// Mutation: History's row dropping the help mark: no "About Nothing found".
test("the Title's History reads the same words, each with its tip", async () => {
  const Page = () => createElement(History, { title: TITLE });
  const page = await mount(Page, `/titles/${TITLE.id}`, answers);
  const states = page.findAll((element) => element.dataset.label === "State").map((cell) => words(cell));
  assert.deepEqual(states, ["Nothing found?", "Failed?", "None fits?"]);
  assert.ok(page.find("About Nothing found", "button"));
});

const want = {
  added_at: at(-3 * 3600),
  best_seen: [],
  choosing: [],
  id: "want_lanternfield00000",
  last_attempt: { at: at(-2 * 3600), outcome: "nothing_found_yet" },
  matched: true,
  missed: [{ job_id: jobs[0].id, part_ids: [], releases: 0, asked: 1, outcome: "nothing_found" }],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, shadowed: 0, unreleased: 0, wants_better: 0 },
  refusals: 0,
  released: "2019-06-01",
  scope: { selection: "all", future: false },
  search_at: at(5 * 3600 + 60),
  searched_at: at(-2 * 3600),
  state: "missing",
  title: { ...TITLE, poster: null, profile_id: "uhd", removed: false, tags: [] },
  summary: {
    title: { ...TITLE, poster: null, profile_id: "uhd", removed: false, tags: [] },
    bytes: 0,
    downloads: [],
    held: false,
    not_found: 0,
    parts_available: 0,
    parts_missing: 1,
    parts_needs_help: 0,
    parts_out: 1,
    parts_out_all: 1,
    parts_processing: 0,
    parts_unreleased: 0,
    resolution: null,
    unchecked: null,
    upgrading: false,
    want_state: "missing",
  },
};

// Mutation: `missedWords` reading a miss with no Releases as failed: the line reads "failed".
// Mutation: `ATTEMPT_OUTCOME_LABEL.nothing_found_yet` read as None fits: the Last search differs.
test("a Want that still looks reads Nothing found yet", async () => {
  const page = await mount(Wants, "/wants", {
    want_list: { items: [want], total: 1, next_offset: null, by_state: [{ state: "missing", wants: 1 }] },
    tracker_list: { trackers: [], scripts: [] },
  });
  const text = page.text();
  assert.match(text, /Last search2 h ago · Nothing found yet\?/);
  assert.match(text, /nothing found yet/);
  assert.doesNotMatch(text, /Failed|failed/);
});
