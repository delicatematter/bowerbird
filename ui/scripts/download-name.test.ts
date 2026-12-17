// pnpm test
// #2443: a Download is named by its Release's name, as its Tracker listed it, on the Want page and on Downloads.
// The client's own name for it sits behind the Downloads row's details mark where the two differ.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { Downloads } = await load<{ Downloads: ComponentType }>("pages/Downloads.tsx");

const TITLE_ID = "title_wrenfield00000000";
const WANT_ID = "want_wrenfield00000000";
const JOB_ID = "job_wrenfield000000000";
const PARTS = ["part_s01e01", "part_s01e02"];
const LISTED = "Wrenfield S01 1080p";
const TORRENT = "Wrenfield.S01.1080p.WEB-DL.DD+2.0.H.264-GRP";

const title = {
  id: TITLE_ID,
  ids: { imdb_id: null, tmdb_id: 1, tvdb_id: null },
  kind: "show",
  name: "Wrenfield",
  needs_pick: false,
  never_upgrade: false,
  poster: null,
  profile_id: "hd",
  removed: false,
  tags: [],
  year: 2020,
};

const part = (number: number) => ({
  absolute: null,
  choosing: false,
  id: PARTS[number - 1],
  name: null,
  number,
  out: true,
  out_date: "2020-01-01",
  queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: "2020-01-01" },
  season: 1,
  shadowed: false,
  state: "downloading",
  title_id: TITLE_ID,
});

const counts = {
  parts_available: 0,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: 2,
  parts_out_all: 2,
  parts_processing: 0,
  parts_unreleased: 0,
};

const season = { ...counts, bytes: 0, first_out_date: "2020-01-01", last_out_date: "2020-01-01", parts: [part(1), part(2)], parts_total: 2, season: 1 };

const figures = {
  bytes: 4_000_000_000,
  bytes_done: 400_000_000,
  bytes_downloaded: null,
  bytes_per_second: 1_000_000,
  bytes_uploaded: null,
  client_download_id: "hash1",
  leechers: 0,
  message: null,
  progress: 0.1,
  ratio: null,
  reported_state: "downloading",
  seconds_left: null,
  seeders: 3,
  state: "downloading",
  stopping: false,
  stuck: null,
  upload_bytes_per_second: null,
};

const progress = { ...figures, part_ids: PARTS, reported_at: "2026-12-14T10:00:00Z" };

const want = {
  added_at: "2026-12-14T09:00:00Z",
  best_seen: [],
  choosing: [],
  id: WANT_ID,
  last_attempt: null,
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 2, error: 0, missing: 0, needs_help: 0, not_started: 0, paused: 0, parts: 2, processing: 0, queued: 0, searching: 0, shadowed: 0, stalled: 0, unreleased: 0, wants_better: 0 },
  refusals: 0,
  released: "2020-01-01",
  scope: { selection: "all", specials: false, future: false },
  search_at: null,
  searched_at: null,
  state: "downloading",
  title,
};

const job = {
  choose_at: null,
  client_download_id: "hash1",
  download: progress,
  id: JOB_ID,
  indexer_id: "tracker",
  last_step: null,
  needs_help: false,
  part_ids: PARTS,
  part_numbers: [
    { season: 1, number: 1 },
    { season: 1, number: 2 },
  ],
  picked: false,
  placed: null,
  refusals: [],
  release_id: "release_1",
  release_name: LISTED,
  release_quality: null,
  release_size: null,
  replaced: [],
  searches: 1,
  shadowed_at: null,
  stage: "fetch",
  started_at: "2026-12-14T09:00:00Z",
  state: "running",
  title,
  title_id: TITLE_ID,
  updated_at: "2026-12-14T09:00:00Z",
  want_id: WANT_ID,
};

/** As the engine serves one Download the client names `torrent`; `releaseName` null when no Job holds it. */
const answers = (torrent: string, releaseName: string | null): Answers => ({
  title_get: {
    ...counts,
    bytes: 0,
    downloads: [progress],
    file_gone: [],
    held: false,
    jobs: [job],
    media_files: [],
    not_found: 0,
    resolution: null,
    seasons: [season],
    title,
    unchecked: null,
    upgrades: [],
    upgrading: false,
    want,
    want_state: "downloading",
  },
  want_get: { needs_help: [], seasons: [season], want },
  job_list: { items: [job], total: 1, next_offset: null },
  warning_list: { items: [], total: 0, next_offset: null },
  refusal_list: { refusals: [], seeding: [] },
  feed_list: { feeds: [] },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
  download_list: {
    client: "ready",
    error: null,
    items: [
      {
        ...figures,
        indexer_id: null,
        job_id: releaseName ? JOB_ID : null,
        name: torrent,
        needs_help: false,
        release_name: releaseName,
        seeding: null,
        seeding_since: null,
        title: releaseName ? title : null,
      },
    ],
    total: 1,
    next_offset: null,
  },
});

/** Each Release name the page draws, without a mark inside it. */
function names(page: Page): string[] {
  return page
    .findAll((element) => element.matches("code.release"))
    .map((code) => {
      const name = code.cloneNode(true) as HTMLElement;
      for (const mark of name.querySelectorAll(".help-mark")) mark.remove();
      return words(name);
    });
}

const marks = (page: Page) => page.findAll((element) => element.matches(".help-mark")).map((mark) => mark.getAttribute("aria-label"));

// Mutation: the Downloads row drawing `download.name` again: it reads the torrent's name, which the Want page never shows.
test("a download whose Release name and torrent name differ shows one name on the Want page and on Downloads", async () => {
  const wantPage = await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, answers(TORRENT, LISTED));
  assert.deepEqual(names(wantPage), [LISTED]);

  const downloads = await mount(Downloads, "/downloads", answers(TORRENT, LISTED));
  assert.deepEqual(names(downloads), [LISTED]);
  assert.doesNotMatch(downloads.text(), /WEB-DL/, "the torrent's name only behind the mark");
});

// Mutation: the mark drawn whatever the names: the same-name row gets one; never drawn: the torrent's name is gone.
test("the torrent's name sits behind the row's details mark only where it differs", async () => {
  const downloads = await mount(Downloads, "/downloads", answers(TORRENT, LISTED));
  const mark = downloads.find(`Details of ${LISTED}`, "BUTTON");
  const tip = document.getElementById(mark.getAttribute("aria-describedby") ?? "");
  assert.equal(tip && words(tip), TORRENT);

  const same = await mount(Downloads, "/downloads", answers(LISTED, LISTED));
  assert.deepEqual(names(same), [LISTED]);
  assert.ok(!marks(same).includes(`Details of ${LISTED}`));
});

// Mutation: the row drawing `release_name` alone: a Download no Job holds has no name.
test("a download no Job holds is named by the client", async () => {
  const downloads = await mount(Downloads, "/downloads", answers(TORRENT, null));
  assert.deepEqual(names(downloads), [TORRENT]);
  assert.ok(!marks(downloads).includes(`Details of ${TORRENT}`));
});
