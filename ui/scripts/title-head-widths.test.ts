// pnpm test
// #2197: a Want page's five head actions sit in one row on every desktop width, and its facts keep room for a
// Profile's bars. Headless Chrome lays it out.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import { done, load, mount, type Answers } from "./page.ts";

after(done);

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");

const TITLE_ID = "title_wrenfield00000000";
const WANT_ID = "want_wrenfield000000000";
const title = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Wrenfield", needs_pick: false,
  never_upgrade: false, profile_id: "made-up-uhd", removed: false, tags: ["film"], year: 2021,
};
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2021-06-01", queued: false,
  release_dates: { cinema: null, digital: "2021-06-01", physical: null, air: null }, season: null, shadowed: false,
  state: "missing", title_id: TITLE_ID, running: "1h34m",
};
const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const season = { ...counts, bytes: 0, first_out_date: "2021-06-01", last_out_date: "2021-06-01", parts: [part], parts_total: 1, season: null };
const progress = { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, unreleased: 0, wants_better: 0 };
const want = {
  added_at: "2026-12-14T09:00:00Z", best_seen: [], choosing: [], id: WANT_ID, last_attempt: null, matched: true, missed: [],
  not_searched: null, picked: [], progress, refusals: 0, scope: { selection: "all", specials: false, future: false }, state: "missing", title,
};
const level = (resolution: string, min: string, target: string, max: string) => ({
  resolution,
  two_hours: { min, target, max, on_target_min: null, on_target_max: null },
});
const empty = { items: [], total: 0, next_offset: null };

const answers: Answers = {
  title_get: {
    ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
    seasons: [season], title, unchecked: null, upgrades: [], upgrading: false, want, want_state: "missing",
  },
  want_get: { needs_help: [], want, seasons: [season] },
  want_search: { jobs: [], not_searched: null, part_ids: ["part_film"] },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, ...empty },
  tag_list: { tags: [{ tag: "film", origin: "classifier" }] },
  warning_list: empty,
  refusal_list: { refusals: [], seeding: [] },
  tracker_list: { scripts: [], trackers: [] },
  profile_list: {
    profiles: [
      {
        id: "made-up-uhd", origin: "builtin", item: { levels: [] }, choose_after: "1h", tolerance: "10%", description: null,
        levels: [level("2160p", "9GB", "20GB", "100GB"), level("1080p", "2.2GB", "6.7GB", "22GB")],
      },
    ],
    new_want_profile_id: "made-up-uhd",
    new_want_users: {},
    titles: {},
    remove_refused: {},
  },
};

type Seen = { width: number; actions: number; rows: number; spilled: string[] };

/** The page's width, the head actions and their rows, and what spills past the facts' right edge. */
const SEEN = `(() => {
  const actions = [...document.querySelectorAll(".title-head .head-actions > *")];
  const facts = document.querySelector(".title-head .facts").getBoundingClientRect();
  return {
    width: document.documentElement.scrollWidth,
    actions: actions.length,
    rows: new Set(actions.map((one) => Math.round(one.getBoundingClientRect().top))).size,
    spilled: [...document.querySelectorAll(".title-head .facts *")]
      .filter((one) => one.getBoundingClientRect().right > facts.right + 1)
      .map((one) => one.className + " " + one.textContent),
  };
})()`;

const WIDTHS = [390, 768, 900, 901, 1024, 1280, 1399, 1400, 1440, 1920, 2560];

// Mutations: the head's middle column back to `minmax(0, 1fr)`: at 1440 Remove… wraps to a row of its own. The
// 901 to 1399 px block dropped: at 901 the page is 1165 px wide.
test("a Want page's five head actions sit in one row from 901 px up, and its facts hold their bars", { skip: noChrome }, async () => {
  await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, answers);
  const body = document.body.innerHTML;
  const seen = measureAll<Seen[]>(WIDTHS.map((width) => ({ body, width, expression: SEEN })));
  WIDTHS.forEach((width, at) => {
    const one = seen[at];
    assert.equal(one.actions, 5, `${width} px: Search now, Pick Release, Change match…, Cancel Want…, Remove…`);
    assert.ok(one.width <= width, `${width} px: the page is ${one.width} px wide`);
    // Below 901 px the facts run the page's width; a max label may sit in the gutter.
    if (width <= 900) return;
    assert.equal(one.rows, 1, `${width} px: the actions take ${one.rows} rows`);
    assert.deepEqual(one.spilled, [], `${width} px: past the facts`);
  });
});
