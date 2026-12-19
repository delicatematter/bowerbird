// pnpm test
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
const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");

const AT = "2026-12-14T10:00:00Z";
const at = (seconds: number) => new Date(Date.now() + seconds * 1000).toISOString();
const TITLE = { id: "title_lanternfield00000", ids: {}, kind: "film", name: "Lantern Field", needs_pick: false, locked: false, year: 2019 };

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

/** How often `pattern` appears in the text, the case aside. */
const times = (text: string, pattern: string) => text.toLowerCase().split(pattern.toLowerCase()).length - 1;

// #2197: the card said "nothing found yet" on its line and again under Last search.
// Mutation: `ATTEMPT_OUTCOME_LABEL.nothing_found_yet` read as None fits: the Last search differs.
// Mutation: `wantLine` naming the last miss again: Nothing found reads twice.
test("a Want's card that still looks reads Missing and Nothing found yet once each", async () => {
  const page = await mount(Wants, "/wants", {
    want_list: { items: [want], total: 1, next_offset: null, by_state: [{ state: "missing", wants: 1 }], open: 1 },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  });
  const card = words(page.findAll((element) => element.classList.contains("card-facts"))[0]!.parentElement!);
  assert.match(card, /Last search2 h ago · Nothing found yet\?/);
  assert.equal(times(card, "Nothing found"), 1, card);
  assert.equal(times(card, "Missing"), 1, card);
  assert.doesNotMatch(page.text(), /Failed|failed/);
});

const part = {
  absolute: null, choosing: false, id: "part_lanternfield0000", name: null, number: null, out: true, out_date: "2019-06-01", queued: false,
  release_dates: { cinema: null, digital: "2019-06-01", physical: null, air: null }, season: null, shadowed: false,
  state: "missing", title_id: TITLE.id,
};
const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const asked = {
  ...want.missed[0], best: null, causes: [], lead: "Nothing found", part_ids: [part.id], profile_id: "uhd",
  terms: [{ indexer_id: "juniperbay", terms: "Lantern Field 2019", releases: 0 }], unsearched: [], unsure: [],
};

// #2197: the page read Missing in its state and as the label of the row below, and Nothing found under the
// state, in that row and under Last search.
// Mutation: `missedLines` keeping the lead its row's word says (`leadSaid` false): Nothing found reads twice.
// Mutation: `wantLine` naming the last miss again: Nothing found reads twice.
// Mutation: `AttemptFacts` leaving out the miss lines: no "asked" line.
test("a Missing film's page that still looks reads Missing and Nothing found once each, and what was asked", async () => {
  const page = await mount(() => createElement(WantPage, { wantId: want.id }), `/wants/${want.id}`, {
    want_get: { needs_help: [], seasons: [{ ...counts, parts: [part], season: null }], want: { ...want, missed: [asked] } },
    title_get: { ...want.summary, file_gone: [], jobs: [], media_files: [], seasons: [], upgrades: [], want: null },
    warning_list: { items: [], total: 0, next_offset: null },
    refusal_list: { refusals: [], seeding: [] },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [{ id: "juniperbay", name: "Juniper Bay" }] },
  });
  const facts = words(page.findAll((element) => element.classList.contains("facts"))[0]!);
  assert.equal(times(facts, "Nothing found"), 1, facts);
  assert.equal(times(facts, "Missing"), 1, facts);
  const last = page.find("Last search", "dt").nextElementSibling!;
  assert.deepEqual([...last.children].map(words), ["2 h ago · Nothing found yet?", "asked Juniper Bay Lantern Field 2019 · 0 Releases"]);
});

// #2619: done since by a scan, the Want's last search no longer says Nothing found yet.
// Mutation: `AttemptFacts` keeping the attempt's word for a done Want: Nothing found yet reads.
test("a Done Want does not read a stale Nothing found yet", async () => {
  const doneWant = { ...want, state: "available", missed: [], summary: { ...want.summary, want_state: "available" } };
  const page = await mount(Wants, "/wants", {
    want_list: { items: [doneWant], total: 1, next_offset: null, by_state: [{ state: "available", wants: 1 }], open: 0 },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  });
  const card = words(page.findAll((element) => element.classList.contains("card-facts"))[0]!.parentElement!);
  assert.match(card, /Last search2 h ago/);
  assert.doesNotMatch(card, /Nothing found/);
});
