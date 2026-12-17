// pnpm test
// #2197: a Want page's five head actions sit in one row on every desktop width, and its facts keep room for a
// Profile's bars. #2191: a show's Title page holds its six, and a 50-character name takes at most two lines from
// 1024 px up. Headless Chrome lays it out.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import { done, load, mount, type Answers } from "./page.ts";

after(done);

// Every load before the first test: a skipped test ends at once, and `done` closes Vite under a later load.
const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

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
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  profile_list: {
    profiles: [
      {
        id: "made-up-uhd", origin: "builtin", item: { levels: [] }, choose_after: "1h", tolerance: "20%", description: null,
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

const WIDTHS = [390, 768, 900, 901, 1024, 1280, 1366, 1440, 1499, 1500, 1920, 2560];

// Mutations: the head's middle column back to `minmax(0, 1fr)`: at 1440 Remove… wraps to a row of its own. The
// 901 to 1499 px block dropped: at 901 the page is wider than the window.
test("a Want page's five head actions sit in one row from 901 px up, and its facts hold their bars", { skip: noChrome }, async () => {
  await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, answers);
  const body = document.body.innerHTML;
  const seen = await measureAll<Seen[]>(WIDTHS.map((width) => ({ body, width, expression: SEEN })));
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

// #2191: a show's Title page, with Move to… as a sixth action.
{
  const TITLE_ID = "title_lighthouse0000000";
  const NAME = "The Lighthouse Keepers of the Far Northern Islands";

  const title = {
    id: TITLE_ID, ids: { imdb_id: "tt0000001", tmdb_id: 7, tvdb_id: null }, kind: "show", name: NAME, needs_pick: false,
    never_upgrade: false, profile_id: "hd", removed: false, status: "continuing", tags: ["show", "documentary", "nature"], year: 2021,
  };
  const part = (season: number, number: number, state: string) => ({
    absolute: null, choosing: false, id: `part_s${season}e${number}`, name: `Chapter ${number}`, number, out: true, out_date: "2021-03-02",
    queued: false, release_dates: { cinema: null, digital: null, physical: null, air: "2021-03-01" }, season, shadowed: false, state,
    title_id: TITLE_ID, running: "1h",
  });
  const season = (number: number, state: string) => {
    const parts = [1, 2, 3, 4].map((episode) => part(number, episode, state));
    const held = state === "available" ? 4 : 0;
    return {
      bytes: held * 2e9, first_out_date: "2021-03-02", last_out_date: "2021-03-02", parts, parts_available: held, parts_missing: 4 - held,
      parts_needs_help: 0, parts_out: 4, parts_out_all: 4, parts_processing: 0, parts_total: 4, parts_unreleased: 0, season: number,
    };
  };
  const seasons = [season(1, "available"), season(2, "missing")];
  const progress = { available: 4, choosing: 0, downloading: 0, missing: 4, needs_help: 0, parts: 8, processing: 0, queued: 0, searching: 0, unreleased: 0, wants_better: 0 };
  const want = { added_at: "2026-12-14T09:00:00Z", id: "want_lighthouse00000000", matched: true, progress, scope: { selection: "all", specials: false, future: true }, state: "missing", title };
  const answers: Answers = {
    title_get: {
      bytes: 8e9, downloads: [], file_gone: [], held: true, jobs: [], media_files: [], not_found: 0, parts_available: 4, parts_missing: 4,
      parts_needs_help: 0, parts_out: 8, parts_out_all: 8, parts_processing: 0, parts_unreleased: 0, resolution: "1080p", seasons, title,
      unchecked: null, upgrades: [], upgrading: false, want, want_state: "missing",
    },
    want_get: { needs_help: [], want: { ...want, best_seen: [], choosing: [], last_attempt: null, picked: [], not_searched: null, refusals: 0, missed: [] }, seasons },
    want_search: { jobs: [], not_searched: null, part_ids: [] },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, ...empty },
    tag_list: { tags: [{ tag: "show", origin: "classifier" }, { tag: "documentary", origin: "classifier" }, { tag: "nature", origin: "user" }] },
    placement_explain: { choice: { media_path_id: "shows", path: "/library/shows" } },
    warning_list: empty,
    refusal_list: { refusals: [], seeding: [] },
    job_list: empty,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {} },
  };

  type Seen = { scroll: number; nameLines: number; actionRows: number; actions: number };

  // Rows are told apart by their tops: a wrapped line or a wrapped button starts lower.
  const HEAD = `(() => {
    const rows = (rects) => new Set(rects.map((rect) => Math.round(rect.top))).size;
    const name = document.createRange();
    name.selectNodeContents(document.querySelector(".title-head h1"));
    const actions = [...document.querySelectorAll(".title-head .head-actions > *")];
    return {
      scroll: document.documentElement.scrollWidth,
      nameLines: rows([...name.getClientRects()]),
      actionRows: rows(actions.map((action) => action.getBoundingClientRect())),
      actions: actions.length,
    };
  })()`;

  const WIDTHS = [390, 768, 1024, 1280, 1366, 1440, 1920, 2560];

  // Mutation: the middle column back to 42rem: at 1440 the actions take two rows.
  for (const colorOff of [false, true]) {
    test(`${colorOff ? "with color off, " : ""}from 1024 px up the name takes two lines at most and the actions one row`, { skip: noChrome }, async () => {
      await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers);
      const body = document.body.innerHTML;
      const seen = await measureAll<Seen[]>(WIDTHS.map((width) => ({ body, width, expression: HEAD })), { colorOff });
      WIDTHS.forEach((width, at) => {
        const { scroll, nameLines, actionRows, actions } = seen[at];
        assert.ok(scroll <= width, `${width} px: the page is ${scroll} px wide`);
        if (width < 1024) return;
        assert.equal(actions, 6, "Search now, Pick Release, Change match…, Cancel Want…, Move to… and Remove…");
        assert.ok(nameLines <= 2, `${width} px: the name takes ${nameLines} lines`);
        assert.equal(actionRows, 1, `${width} px: the actions take ${actionRows} rows`);
      });
    });
  }

  // #2465: a short name leaves the head shorter than the poster; the facts still follow the tags at the head's row gap.
  // Mutation: the poster in the first row alone: at 1024 px the facts sit lower.
  test("where the facts go under the name, they follow the tag row at the head's row gap", { skip: noChrome }, async () => {
    const short = JSON.parse(JSON.stringify(answers).replaceAll(NAME, "Tern")) as Answers;
    await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, short);
    const body = document.body.innerHTML;
    const GAP = `(() => {
      const facts = document.querySelector(".title-head .facts");
      return {
        gap: Math.round(facts.getBoundingClientRect().top - document.querySelector(".tag-editor").getBoundingClientRect().bottom),
        expected: Math.round(parseFloat(getComputedStyle(document.querySelector(".title-head")).rowGap) + parseFloat(getComputedStyle(facts).marginTop)),
      };
    })()`;
    const widths = [1024, 1280, 1440];
    const seen = await measureAll<{ gap: number; expected: number }[]>(widths.map((width) => ({ body, width, expression: GAP })));
    widths.forEach((width, at) => assert.equal(seen[at].gap, seen[at].expected, `${width} px: tags to facts`));
  });
}
