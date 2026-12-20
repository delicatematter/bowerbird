// pnpm test
// #1884: why a search took nothing reads in words, Trackers by name, and no reason line ends on a separator.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, type Page } from "./page.ts";
import { HINTS } from "../src/hints.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE_ID = "title_lanternhollow000";
const WANT_ID = "want_lanternhollow0000";
const TITLE = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 1, tvdb_id: null }, kind: "film", name: "Lantern Hollow", needs_pick: false,
  locked: false, profile_id: "hd", removed: false, tags: [], year: 2021,
};
const TRACKER = { id: "juniperbay", name: "Juniper Bay" };
// The served lead, as `Missed::write_words` writes it.
const LEAD = "12 outside the Profile, 4 in other languages, 1 already refused";
const RELEASE = "Lantern.Hollow.2021.2160p.WEB-DL-GRP";

const missed = (over: object) => ({
  job_id: "job_judged", part_ids: ["part_film"], profile_id: "hd", releases: 17, asked: 1, causes: [], best: null,
  unsearched: [], unsure: [], lead: LEAD, terms: [], ...over,
});
const JUDGED = missed({
  best: {
    release_name: RELEASE, quality: { source: "web_dl", resolution: "2160p", modifier: null }, ruled_out: "no_level", rule: null,
    reason: "", lacked: "no Level for 2160p",
  },
  unsearched: ["juniperbay"],
});
const EMPTY = missed({ job_id: "job_empty", releases: 0, lead: "Nothing found", terms: [{ indexer_id: "juniperbay", terms: "tt0000001", releases: 0 }] });
const UNSEARCHED = missed({ job_id: "job_unsearched", releases: 0, asked: 0, lead: "Not searched: juniperbay", unsearched: ["juniperbay"] });

const step = (one: { lead: string }) => ({
  stage: "decide", step: "choose", outcome: "failed", reason: one.lead, detail: { name: "missed", missed: one }, happened_at: AT,
});
const job = (id: string, one: { lead: string }) => ({
  choose_at: null, client_download_id: null, download: null, id, indexer_id: null, last_step: step(one), needs_help: false,
  part_ids: [], part_numbers: [], picked: false, placed: null, refusals: [], release_id: null, release_name: null,
  release_quality: null, release_size: null, replaced: [], stage: "decide", state: "failed", title: TITLE, title_id: TITLE_ID,
  updated_at: AT, want_id: null,
});
const JOBS = [job("job_judged", JUDGED), job("job_empty", EMPTY), job("job_unsearched", UNSEARCHED)];

const activity = () =>
  mount(Activity, "/activity", {
    feed_list: { feeds: [] },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [TRACKER] },
    job_list: (args: Record<string, unknown>) =>
      args.state === "running" ? { items: [], next_offset: null, total: 0 } : { items: JOBS, next_offset: null, total: JOBS.length },
    job_get: (args: { job_id: string }) => ({ steps: [JOBS.find((one) => one.id === args.job_id)!.last_step] }),
    event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
  });

const counts = {
  parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0,
};
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2021-01-01", queued: false,
  release_dates: { cinema: null, digital: "2021-01-01", physical: null, air: null }, season: null, shadowed: false,
  state: "missing", title_id: TITLE_ID,
};
const wantPage = (misses: object[], over: object = {}) =>
  mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, {
    adapter_list: { adapters: [] }, tracker_list: { trackers: [TRACKER] },
    want_get: {
      needs_help: [],
      seasons: [{ ...counts, parts: [part], season: null }],
      want: {
        added_at: AT, choosing: [], id: WANT_ID, matched: true, missed: misses, not_searched: null, picked: [],
        progress: { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0 },
        refusals: 0, scope: { selection: "all", specials: false, future: false }, state: "missing", title: TITLE, ...over,
      },
    },
    title_get: {
      ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
      seasons: [], title: TITLE, unchecked: null, upgrades: [], upgrading: false, want: null,
    },
    warning_list: { items: [], total: 0, next_offset: null },
    refusal_list: { refusals: [], seeding: [] },
  });

/** Every element's own line of text, the ones a separator could end. */
const lines = (root: Element) =>
  [...root.querySelectorAll("li, p, td, dd, span")].map((element) => (element.textContent ?? "").replace(/\s+/g, " ").trim());

const rowOf = (page: Page, id: string) =>
  page.findAll((element) => element.classList.contains("job-head"))[JOBS.findIndex((one) => one.id === id)]!;

// Mutation: `endedReason` reading the served lead, ids and all: the Juniper Bay match fails.
test("Activity reads each miss's reason, a Tracker by its name", async () => {
  const text = (await activity()).text();
  assert.match(text, new RegExp(`Lantern Hollow \\(2021\\) · ${LEAD}`));
  assert.match(text, /Lantern Hollow \(2021\) · Not searched: Juniper Bay/);
  assert.doesNotMatch(text, /juniperbay/);
});

// Mutation: `Outcome` drawing `missed.lead` alone: the closest and the Tracker names are gone.
test("a miss's step names the closest quality and each Tracker by name", async () => {
  const page = await activity();
  for (const one of JOBS) await page.click(rowOf(page, one.id));
  const text = page.text();
  assert.match(text, new RegExp(`${LEAD} · closest: WEB-DL 2160p, no Level for 2160p · not searched: Juniper Bay`));
  assert.match(text, /Nothing found · asked Juniper Bay tt0000001 · 0/);
  assert.doesNotMatch(text, /juniperbay/);
  assert.deepEqual(lines(document.body).filter((line) => /·$/.test(line)), []);
});

// Mutation: put back `{" · "}` before the closest Release's name: the miss's line ends on a separator.
test("the Want page's Last search lines read words and Tracker names, the closest Release on a line of its own", async () => {
  const page = await wantPage([JUDGED, UNSEARCHED]);
  const missing = page.find("Last search", "dt").nextElementSibling!;
  const [when, judged, unsearched] = [...missing.children].map((line) => (line.textContent ?? "").replace(/\s+/g, " ").trim());
  assert.equal(when, "Never");
  assert.equal(judged, `${LEAD} · closest: WEB-DL 2160p, no Level for 2160p · not searched: Juniper Bay${RELEASE}`);
  assert.equal(missing.querySelector("code.release")?.textContent, RELEASE);
  assert.equal(unsearched, "Not searched: Juniper Bay");
  assert.deepEqual(lines(missing).filter((line) => /·$/.test(line)), []);
});

// #2747: None fits names no cause of its own; the lead beside it does.
// Mutation: the none_fit tip back to "Releases seen, none within the Profile": both fail.
// Mutation: `MissedWords` dropping the lead: both fail.
const NONE_FIT = { last_attempt: { at: AT, outcome: "none_fit" }, searched_at: AT };
const tipOf = (page: Page) => {
  const mark = page.find("About None fits", "button");
  return document.getElementById(mark.getAttribute("aria-describedby")!)?.textContent;
};

test("a Want that found only packs holding episodes left out reads None fits, none taken, and says why", async () => {
  const lead = "1 season pack holds episodes left out";
  const page = await wantPage([missed({ releases: 1, causes: [{ ruled_out: "left_out", rule: null, releases: 1 }], lead })], NONE_FIT);
  assert.equal(tipOf(page), HINTS["attempt.none_fit"]);
  assert.doesNotMatch(page.text(), /within the Profile/);
  assert.match(page.text(), new RegExp(lead));
});

test("a Want whose Releases met no Level still says outside the Profile", async () => {
  const lead = "3 outside the Profile";
  const page = await wantPage([missed({ releases: 3, causes: [{ ruled_out: "no_level", rule: null, releases: 3 }], lead })], NONE_FIT);
  assert.equal(tipOf(page), HINTS["attempt.none_fit"]);
  assert.match(page.text(), new RegExp(lead));
});
