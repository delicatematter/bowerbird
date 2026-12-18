// pnpm test
// #1878: a running Download reads one word for its state on every page, from `downloadWord`;
// the client's own word ("stalled") never shows as a state. #1989: a paused or failed one too.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { StuckKind } from "../src/types.ts";
import { done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");
const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { Downloads } = await load<{ Downloads: ComponentType }>("pages/Downloads.tsx");

const TITLE_ID = "title_wrenfield00000000";
const WANT_ID = "want_wrenfield000000000";
const JOB_ID = "job_wrenfield0000000000";
const PARTS = ["part_s01e01", "part_s01e02"];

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

const season = {
  ...counts,
  bytes: 0,
  first_out_date: "2020-01-01",
  last_out_date: "2020-01-01",
  parts: [part(1), part(2)],
  parts_total: 2,
 
  season: 1,
};

/** Stuck, or stopped in the client: Paused, or Error on its own fault. */
type Kind = StuckKind | "paused" | "error";

const isStuck = (kind: Kind): kind is StuckKind => kind === "not_started" || kind === "stalled";

/** As qBittorrent reports a torrent with no peer: `stalledDL`, which it words "stalled". */
const figures = (kind: Kind) => ({
  bytes: 4_000_000_000,
  bytes_done: kind === "not_started" ? 0 : 400_000_000,
  bytes_downloaded: null,
  bytes_per_second: 0,
  bytes_uploaded: null,
  client_download_id: "hash1",
  leechers: 0,
  message: isStuck(kind) ? "stalled" : null,
  progress: kind === "not_started" ? 0 : 0.1,
  ratio: null,
  reported_state: isStuck(kind) ? "stalledDL" : kind === "paused" ? "pausedDL" : "error",
  seconds_left: null,
  seeders: 0,
  state: isStuck(kind) ? "downloading" : kind,
  stopping: false,
  stuck: isStuck(kind) ? { kind, since: "2026-12-01T00:00:00Z" } : null,
  upload_bytes_per_second: null,
});

const progress = (kind: Kind) => ({ ...figures(kind), part_ids: PARTS, reported_at: "2026-12-14T10:00:00Z" });

const wantProgress = (kind: Kind) => ({
  available: 0,
  choosing: 0,
  downloading: 0,
  error: kind === "error" ? 2 : 0,
  missing: 0,
  needs_help: 0,
  not_started: kind === "not_started" ? 2 : 0,
  paused: kind === "paused" ? 2 : 0,
  parts: 2,
  processing: 0,
  queued: 0,
  searching: 0,
  shadowed: 0,
  stalled: kind === "stalled" ? 2 : 0,
  unreleased: 0,
  wants_better: 0,
});

const want = (kind: Kind) => ({
  added_at: "2026-12-14T09:00:00Z",
  best_seen: [],
  choosing: [],
  id: WANT_ID,
  last_attempt: null,
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: wantProgress(kind),
  refusals: 0,
  released: "2020-01-01",
  scope: { selection: "all", specials: false, future: false },
  search_at: null,
  searched_at: null,
  state: kind,
  title,
});

/** As `want_list` lists it: with its Title counted for the Library's card. */
const listed = (kind: Kind) => ({
  ...want(kind),
  summary: {
    ...counts,
    bytes: 0,
    downloads: [progress(kind)],
    held: false,
    not_found: 0,
    resolution: null,
    title,
    unchecked: null,
    upgrading: false,
    want_state: kind,
  },
});

const job = (kind: Kind) => ({
  choose_at: null,
  client_download_id: "hash1",
  download: progress(kind),
  id: JOB_ID,
  indexer_id: null,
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
  release_id: null,
  release_name: "Wrenfield.S01.1080p.WEB-DL-GRP",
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
});

const answers = (kind: Kind): Answers => ({
  title_get: {
    ...counts,
    bytes: 0,
    downloads: [progress(kind)],
    file_gone: [],
    held: false,
    jobs: [job(kind)],
    media_files: [],
    not_found: 0,
    resolution: null,
    seasons: [season],
    title,
    unchecked: null,
    upgrades: [],
    upgrading: false,
    want: want(kind),
    want_state: kind,
  },
  want_get: { needs_help: [], seasons: [season], want: want(kind) },
  want_list: { items: [listed(kind)], total: 1, next_offset: null, by_state: [{ state: kind, wants: 1 }], open: 1 },
  job_list: { items: [job(kind)], total: 1, next_offset: null },
  warning_list: { items: [], total: 0, next_offset: null },
  refusal_list: { refusals: [], seeding: [] },
  feed_list: { feeds: [] },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
  download_list: {
    client: "ready",
    error: null,
    items: [
      {
        ...figures(kind),
        job_id: JOB_ID,
        name: "Wrenfield.S01.1080p.WEB-DL-GRP",
        needs_help: false,
        seeding: null,
        seeding_since: null,
        title,
      },
    ],
    total: 1,
    next_offset: null,
  },
});

const WORD: Record<Kind, string> = { not_started: "Not started", stalled: "Stalled", paused: "Paused", error: "Error" };

/** The words the page shows beside `heading`: the panel it heads, or the value its label names. */
function under(page: Page, heading: string): string {
  const head = page.findAll((element) => ["H2", "DT"].includes(element.tagName) && words(element) === heading)[0];
  assert.ok(head, `no ${heading}`);
  const value = head.tagName === "DT" ? head.nextElementSibling : head.parentElement;
  assert.ok(value);
  return words(value);
}

/** No other state word, and never the client's own one. */
function onlyWord(text: string, kind: Kind, where: string) {
  assert.match(text, new RegExp(WORD[kind]), where);
  assert.doesNotMatch(text, /Downloading|downloading|Queued/, where);
  assert.doesNotMatch(text, kind === "stalled" ? /\bstalled\b/ : /stalled/i, where);
}

// Mutation: `downloadWord` reads `state` before `stuck`: every page reads Downloading. #1989: the Want counting a
// paused Download as downloading: the counts line and the Want's word read Downloading.
for (const kind of ["not_started", "stalled", "paused", "error"] as const) {
  test(`a Download ${kind} reads ${WORD[kind]} on every page`, async () => {
    const titlePage = await mount(
      () => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }),
      `/titles/${TITLE_ID}`,
      answers(kind),
    );
    onlyWord(under(titlePage, "State"), kind, "Title page State");
    const episodes = under(titlePage, "Episodes");
    assert.doesNotMatch(episodes, /downloading/, "the counts line counts with the State's word");
    onlyWord(under(titlePage, "Downloads"), kind, "Title page Downloads panel");
    const rows = titlePage.findAll((element) => element.matches("table.episodes tr"));
    assert.equal(rows.length, 2);
    for (const row of rows) onlyWord(words(row), kind, "an episode row");
    onlyWord(titlePage.text(), kind, "the whole Title page");

    const wantPage = await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, answers(kind));
    onlyWord(under(wantPage, "State"), kind, "Want page State");
    onlyWord(wantPage.text(), kind, "the whole Want page");

    const wants = await mount(Wants, "/wants", answers(kind));
    onlyWord(words(wants.findAll((element) => element.matches(".grid > li"))[0]), kind, "the Wants card");

    const activity = await mount(Activity, "/activity", answers(kind));
    onlyWord(words(activity.findAll((element) => element.matches(".job-head"))[0]), kind, "Activity's Job row");

    const downloads = await mount(Downloads, "/downloads", answers(kind));
    onlyWord(words(downloads.findAll((element) => element.tagName === "TBODY")[0]), kind, "the Downloads list");
  });
}

/** Each line outside words.ts that maps a Download's state to a word itself. */
function ownMappings(path: string, source: string): string[] {
  return source.split("\n").flatMap((line, i) => (/\.stuck\b|\.reported_state\b|DOWNLOAD_WORDS\[/.test(line) ? [`${path}:${i + 1}`] : []));
}

function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return sources(path);
    return /\.tsx?$/.test(entry.name) && !["words.ts", "types.ts"].includes(entry.name) ? [path] : [];
  });
}

// Mutation: a page reads `download.stuck` or indexes DOWNLOAD_WORDS by state: the list names it.
test("only downloadWord maps a Download's state to a word", () => {
  assert.equal(ownMappings("probe.tsx", "const w = d.stuck ? 'x' : DOWNLOAD_WORDS[d.state];").length, 1);
  assert.equal(ownMappings("probe.tsx", "<span>{download.reported_state}</span>").length, 1);
  const src = new URL("../src", import.meta.url).pathname;
  const found = sources(src).flatMap((path) => ownMappings(relative(src, path), readFileSync(path, "utf8")));
  assert.deepEqual(found, []);
});

/** `answers("stalled")` with every copy of its one Download given `figures`. */
function reported(figures: object, moving: boolean): Answers {
  const given = answers("stalled");
  const titleGot = given.title_get as { downloads: object[]; jobs: { download: object }[] };
  titleGot.downloads = titleGot.downloads.map((d) => ({ ...d, ...figures }));
  titleGot.jobs = titleGot.jobs.map((j) => ({ ...j, download: { ...j.download, ...figures } }));
  const list = given.download_list as { items: object[] };
  list.items = list.items.map((d) => ({ ...d, ...figures }));
  if (moving) {
    const wantGot = { ...want("stalled"), state: "downloading", progress: { ...wantProgress("stalled"), stalled: 0, downloading: 2 } };
    (given.want_get as { want: object }).want = wantGot;
  }
  return given;
}

/** The first Downloads row's cell under `heading`. */
function cell(page: Page, heading: string): string {
  const heads = page.findAll((element) => element.tagName === "TH").map(words);
  const row = page.findAll((element) => element.matches("tbody tr"))[0];
  assert.ok(row && heads.includes(heading), `no ${heading} column`);
  return words(row.children[heads.indexOf(heading)]);
}

const FIGURES = { bytes_per_second: 1_500_000, seeders: 12 };

// #2228. Mutation: `downloadFigures` gating seeders on the Downloading word: the Stalled row loses "12"; the row
// reading `bytes_per_second` itself: the Stalled row shows a speed; the Speed and Seeders cells swapped.
test("a Downloads row reads the same speed and seeders as its Want page", async () => {
  const moving = () => reported({ ...FIGURES, message: null, reported_state: "downloading", stuck: null }, true);
  const wantPage = await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, moving());
  const panel = under(wantPage, "Downloads");
  assert.match(panel, /↓ 1\.5MB\/s/);
  assert.match(panel, /12 seeders/);
  const downloads = await mount(Downloads, "/downloads", moving());
  const figures = cell(downloads, "Download");
  assert.match(figures, /↓ 1\.5MB\/s/);
  assert.match(figures, /12 seeders/);

  const stalled = () => reported(FIGURES, false);
  const stalledPanel = under(await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, stalled()), "Downloads");
  assert.doesNotMatch(stalledPanel, /MB\/s/);
  assert.match(stalledPanel, /12 seeders/);
  const stalledRow = await mount(Downloads, "/downloads", stalled());
  assert.doesNotMatch(cell(stalledRow, "Download"), /MB\/s/);
  assert.match(cell(stalledRow, "Download"), /12 seeders/);
});
