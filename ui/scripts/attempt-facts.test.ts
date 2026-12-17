// pnpm test
// #2224: a Want's card on Wants and its page read one last and one next search.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");
const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");

const at = (seconds: number) => new Date(Date.now() + seconds * 1000).toISOString();
const MINUTE = 60;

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
  poster: null,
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
const summary = { ...counts, title, bytes: 0, downloads: [], held: false, not_found: 0, resolution: null, unchecked: null, upgrading: false };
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
const want = {
  added_at: at(-5 * 60 * MINUTE),
  best_seen: [],
  choosing: [],
  id: WANT_ID,
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, unreleased: 0, wants_better: 0 },
  refusals: 0,
  scope: { selection: "all", specials: false, future: false },
  title,
};

/** The Want's `dt` rows' values on its card and on its page. */
async function bothPages(served: Record<string, unknown>) {
  const detail = { ...want, ...served };
  const card = await mount(Wants, "/wants", {
    want_list: { items: [{ ...detail, summary: { ...summary, want_state: detail.state } }], total: 1, next_offset: null, by_state: [], open: 0 },
  });
  const cardRows = { last: row(card, "Last search"), next: row(card, "Next search") };
  const page = await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, {
    want_get: { needs_help: [], seasons: [{ ...counts, parts: [part], season: null }], want: detail },
    title_get: { ...summary, file_gone: [], jobs: [], media_files: [], seasons: [], upgrades: [], want: null },
    warning_list: { items: [], total: 0, next_offset: null },
  });
  return { card: cardRows, page: { last: row(page, "Last search"), next: row(page, "Next search") } };
}

function row(page: Page, label: string): string | null {
  const term = page.findAll((element) => element.tagName === "DT" && words(element) === label)[0];
  return term?.nextElementSibling ? words(term.nextElementSibling) : null;
}

// The server serves a matched Want's `last_attempt.at` as its `searched_at`.
// Mutation: the Next search row read from `match_at`: no "in 20 min".
test("a search that failed 8 min ago reads one last and one next search on its card and its page", async () => {
  const searched = at(-8 * MINUTE);
  const read = await bothPages({
    state: "missing",
    searched_at: searched,
    last_attempt: { at: searched, outcome: "failed" },
    search_at: at(20 * MINUTE + 30),
  });
  assert.deepEqual(read.card, read.page);
  assert.match(read.page.last ?? "", /^8 min ago · Failed/);
  assert.equal(read.page.next, "in 20 min");
});

// #1902: a canceled Want keeps its last search and has no outcome to show.
// Mutation: the last search read from `last_attempt.at` alone: "Never".
test("a canceled Want reads its last search the same on its card and its page", async () => {
  const read = await bothPages({ state: "canceled", searched_at: at(-3 * 60 * MINUTE), last_attempt: null });
  assert.deepEqual(read.card, read.page);
  assert.equal(read.page.last, "3 h ago");
  assert.equal(read.page.next, null);
});
