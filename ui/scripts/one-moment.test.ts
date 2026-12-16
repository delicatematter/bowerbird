// node --test scripts/
// #1887: a past or coming moment reads one way on every page (ui.md, "A moment reads one way").
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { after, test } from "node:test";
import { createElement, type ComponentType, type ReactNode } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { Schedules } = await load<{ Schedules: ComponentType }>("pages/Schedules.tsx");
const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: ReactNode }> }>("fields.tsx");

const at = (seconds: number) => new Date(Date.now() + seconds * 1000).toISOString();
const HOUR = 3600;

const WANT_ID = "want_tallowmere0000000";
const TITLE_ID = "title_tallowmere000000";
const PART_ID = "part_tallowmere0000000";
const title = {
  id: TITLE_ID,
  ids: { imdb_id: null, tmdb_id: 1, tvdb_id: null },
  kind: "film",
  name: "Tallowmere",
  needs_pick: false,
  never_upgrade: false,
  profile_id: "hd",
  removed: false,
  tags: [],
  year: 2020,
};
const counts = {
  parts_available: 0,
  parts_missing: 1,
  parts_needs_help: 0,
  parts_out: 1,
  parts_out_all: 1,
  parts_processing: 0,
  parts_unreleased: 0,
};
const part = {
  absolute: null,
  choosing: false,
  id: PART_ID,
  name: null,
  number: null,
  out: true,
  out_date: "2020-01-01",
  queued: false,
  release_dates: { cinema: null, digital: "2020-01-01", physical: null, air: null },
  season: null,
  shadowed: false,
  state: "missing",
  title_id: TITLE_ID,
};
const wantAnswers = {
  want_get: {
    needs_help: [],
    seasons: [{ ...counts, parts: [part], season: null }],
    want: {
      added_at: at(-5 * HOUR),
      choosing: [],
      id: WANT_ID,
      matched: true,
      missed: [{ job_id: "job_tallowmere00000000", part_ids: [PART_ID], releases: 3, asked: 1, causes: [], best: null, lead: "3 outside the Profile", terms: [], unsearched: [], unsure: [] }],
      not_searched: null,
      picked: [],
      progress: { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, unreleased: 0, wants_better: 0 },
      refusals: 0,
      scope: { selection: "all", specials: false, future: false },
      search_at: at(20 * 60 + 30),
      searched_at: at(-3 * HOUR),
      state: "missing",
      title,
    },
  },
  title_get: {
    ...counts,
    bytes: 0,
    downloads: [],
    file_gone: [],
    held: false,
    jobs: [],
    media_files: [],
    not_found: 0,
    resolution: null,
    seasons: [],
    title,
    unchecked: null,
    upgrades: [],
    upgrading: false,
    want: null,
  },
  warning_list: { items: [], total: 0, next_offset: null },
};

// Mutation: WantPage's state line without `searched={false}`: "searched 3 h ago" joins "Last search".
test("the Want page reads its last search once, and every moment as ago or ahead", async () => {
  const page = await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, wantAnswers);
  const text = page.text();
  assert.equal(text.match(/3 h ago/g)?.length, 1, "the last search shows once");
  assert.doesNotMatch(text, /searched/);
  assert.match(text, /Last search3 h ago/);
  assert.match(text, /Added5 h ago/);
  assert.match(text, /Next searchin 20 min/);
});

const schedule = (name: string, id: string, started: number, next: number) => ({
  id,
  name,
  description: `What ${name} does.`,
  on: true,
  when: "15m",
  next_run_at: at(next),
  running_since: null,
  runs: [{ by: null, failed: false, finished_at: at(started + 1), id: `run_${id}`, outcome: "0 Titles", schedule_id: id, started_at: at(started) }],
});

// Mutation: the Last run cell back on the clock-only label: "2 h ago" reads "10:04".
test("Schedules reads a last run as ago and a next run within the hour as minutes ahead", async () => {
  const answers = {
    schedule_list: {
      schedules: [schedule("feed_poll", "schedule_feed", -2 * HOUR, 15 * 60 + 30), schedule("retention", "schedule_keep", -3 * 86_400, -60)],
    },
  };
  const page = await mount(() => createElement(DraftProvider, null, createElement(Schedules)), "/settings/schedules", answers);
  const cell = (row: string, label: string) =>
    page.find(row, "code").closest("tr")?.querySelector(`[data-label="${label}"]`)?.textContent;
  assert.equal(cell("feed_poll", "Last run"), "2 h ago\u00a0· 0 Titles");
  assert.equal(cell("feed_poll", "Next run"), "in 15 min");
  assert.match(cell("retention", "Last run") ?? "", /^\d{1,2} [A-Z][a-z]{2}( \d{4},)? \d\d:\d\d\u00a0· 0 Titles$/, "past a day: its day");
  assert.equal(cell("retention", "Next run"), "now", "a run due and not yet started");
});

function sources(folder: string): string[] {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) return sources(path);
    return /\.tsx?$/.test(entry.name) && entry.name !== "types.ts" ? [path] : [];
  });
}

// Mutation: Downloads' Seeding since back on `timeLabel(download.seeding_since)`.
test("no page formats a moment itself: momentLabel or When, and the full time only on hover", () => {
  const src = join(import.meta.dirname, "..", "src");
  const wrong: string[] = [];
  for (const path of sources(src)) {
    if (path.endsWith("words.ts")) continue;
    const code = readFileSync(path, "utf8");
    const name = path.slice(src.length + 1);
    for (const match of code.matchAll(/(title=\{)?timeLabel\(/g)) if (!match[1]) wrong.push(`${name}: timeLabel outside a title`);
    for (const match of code.matchAll(/dateLabel\(([^)]*)\)/g)) if (/_at\b/.test(match[1])) wrong.push(`${name}: dateLabel(${match[1]})`);
    if (/toLocale(Date|Time)?String\(/.test(code)) wrong.push(`${name}: toLocaleString`);
  }
  assert.deepEqual(wrong, []);
});
