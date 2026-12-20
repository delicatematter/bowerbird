// pnpm test
// #456, BEHAVIORS.md 5.3: on the Library, the Title page, Wants and Activity a running Download shows the percent,
// speed and time left of the client's last report. Between reports nothing moves: only its age shows, once stale.
// The next report on the Live stream replaces the figures.
import assert from "node:assert/strict";
import { after, afterEach, beforeEach, mock, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import { done, load, mount, settle, words, type Answers, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");
const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");

const REPORTED = "2026-12-14T10:00:00Z";
const TITLE_ID = "title_wrenfield00000000";
const WANT_ID = "want_wrenfield000000000";
const JOB_ID = "job_wrenfield0000000000";
const PART = "part_wrenfield";

const title = { id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 1, tvdb_id: null }, kind: "show", name: "Wrenfield", needs_pick: false, locked: false, poster: null, profile_id: "hd", removed: false, tags: [], year: 2020 };

/** As the client reported it at `reported_at`: 25% at 512 KB/s with 3 minutes left. */
const report = (more: Record<string, unknown> = {}) => ({
  bytes: 4_000_000_000,
  bytes_done: 1_000_000_000,
  bytes_downloaded: 1_000_000_000,
  bytes_per_second: 512_000,
  bytes_uploaded: 0,
  client_download_id: "hash1",
  leechers: 0,
  message: null,
  part_ids: [PART],
  progress: 0.25,
  ratio: 0,
  reported_at: REPORTED,
  reported_state: "downloading",
  seconds_left: 180,
  seeders: 4,
  state: "downloading",
  stopping: false,
  stuck: null,
  upload_bytes_per_second: 0,
  ...more,
});

const counts = { parts_available: 0, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const summary = { ...counts, bytes: 0, downloads: [report()], held: false, not_found: 0, resolution: null, title, unchecked: null, upgrading: false, want_state: "downloading" };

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
  progress: { available: 0, choosing: 0, downloading: 1, missing: 0, needs_help: 0, parts: 1, processing: 0, queued: 0 },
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
  download: report(),
  id: JOB_ID,
  indexer_id: null,
  last_step: null,
  needs_help: false,
  part_ids: [PART],
  part_numbers: [{ season: 1, number: 1 }],
  picked: false,
  placed: null,
  refusals: [],
  release_id: null,
  release_name: "Wrenfield.S01E01.1080p.WEB-DL-GRP",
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

const NONE = { items: [], total: 0, next_offset: null };
const answers: Answers = {
  title_list: { all: 1, items: [summary], media_paths: [], total: 1, next_offset: null },
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  library_scan: { started_at: REPORTED, media_paths: [] },
  title_get: {
    ...summary,
    file_gone: [],
    jobs: [job],
    media_files: [],
    seasons: [{ ...counts, bytes: 0, first_out_date: "2020-01-01", last_out_date: "2020-01-01", parts_total: 1, season: 1, parts: [{ absolute: null, choosing: false, id: PART, name: null, number: 1, out: true, out_date: "2020-01-01", queued: false, release_dates: {}, season: 1, shadowed: false, state: "downloading", title_id: TITLE_ID }] }],
    upgrades: [],
    want,
  },
  want_list: { items: [{ ...want, summary }], total: 1, next_offset: null, by_state: [{ state: "downloading", wants: 1 }], open: 1 },
  job_list: { items: [job], total: 1, next_offset: null },
  warning_list: NONE,
  refusal_list: { refusals: [], seeding: [] },
  feed_list: { feeds: [] },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [], titles: {} },
  tracker_list: { trackers: [] },
};

const card = (page: Page) => page.findAll((element) => element.matches(".grid > li"))[0]!;

/** Each page, where it draws the Download, and the figures it leads with for 25% and for 50%. A Library card says the percent alone. */
const PAGES: { name: string; open: () => Promise<Page>; drawn: (page: Page) => HTMLElement; first: string; next: string }[] = [
  { name: "the Library", open: () => mount(Library, "/", answers), drawn: card, first: "Downloading 25%", next: "Downloading 50%" },
  {
    name: "the Title page",
    open: () => mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers),
    drawn: (page) => page.findAll((element) => element.tagName === "H2" && words(element) === "Downloads")[0]!.parentElement!,
    first: "25% · ↓ 512KB/s · 3 min left",
    next: "50% · ↓ 2MB/s · 1 min left",
  },
  { name: "Wants", open: () => mount(Wants, "/wants", answers), drawn: card, first: "25% · ↓ 512KB/s · 3 min left", next: "50% · ↓ 2MB/s · 1 min left" },
  {
    name: "Activity",
    open: () => mount(Activity, "/activity", answers),
    drawn: (page) => page.findAll((element) => element.matches("li.job"))[0]!,
    first: "25% · ↓ 512KB/s · 3 min left",
    next: "50% · ↓ 2MB/s · 1 min left",
  },
];

/** Moves the clock: the pages redraw on their one-second tick. */
async function wait(ms: number) {
  await act(async () => mock.timers.tick(ms));
  await settle();
}

const AGE = / · reported \d+ s ago/;

beforeEach(() => {
  mock.timers.enable({ apis: ["Date", "setInterval"], now: Date.parse(REPORTED) + 2_000 });
  // The stream's copies are kept across mounts: the test before's last report would be drawn over this one's.
  emit({ kind: "reload" });
});
// The page's one-second clock is shared and outlives a mount: drawing nothing stops it before its fake timer goes.
afterEach(async () => {
  await mount(() => null, "/", {});
  mock.timers.reset();
});

// Mutations: `DownloadBar` counting `seconds_left` down from `reported_at`: the time left moves between reports.
// `keepDownloads` ignoring a `downloads` batch: the next report never shows. A downloading card drawing its own
// copy, not `liveDownload`'s: the Library keeps 25%.
for (const { name, open, drawn, first, next } of PAGES) {
  test(`${name} shows the last report's figures, which stand still until the next report`, async () => {
    const page = await open();
    const fresh = words(drawn(page));
    assert.ok(fresh.includes(first), fresh);
    assert.doesNotMatch(fresh, /reported/, "a fresh report shows no age");

    await wait(30_000);
    const later = words(drawn(page));
    assert.equal(later.replace(AGE, ""), fresh, "nothing moves between reports");
    if (name !== "the Library") assert.match(later, / · reported 32 s ago/);

    const now = new Date(Date.now()).toISOString();
    const second = report({ progress: 0.5, bytes_done: 2_000_000_000, bytes_per_second: 2_000_000, seconds_left: 60, reported_at: now });
    await act(async () => emit({ kind: "nudge", nudge: { name: "downloads", downloads: [second] } }));
    await wait(1_000);
    const replaced = words(drawn(page));
    assert.ok(replaced.includes(next), replaced);
    assert.doesNotMatch(replaced, /25%|reported/);
  });
}
