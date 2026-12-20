// pnpm test
// #2865: an episode a Shadow choice holds counts as shadowed on the Title page and its season row,
// and the number after "of" leaves out an episode not out yet, on the Wants card too.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");

const TITLE_ID = "title_saltandharbor00000";

const title = {
  id: TITLE_ID,
  ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null },
  kind: "show",
  name: "Salt and Harbor",
  needs_pick: false,
  locked: false,
  poster: null,
  profile_id: "hd",
  removed: false,
  tags: [],
  year: 2007,
};

const part = (season: number, number: number, state: string, shadowed = false, out = true) => ({
  absolute: null,
  choosing: false,
  id: `part_s${season}e${number}`,
  name: null,
  number,
  out,
  out_date: out ? "2013-05-03" : "2027-03-02",
  queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: out ? "2013-05-03" : "2027-03-02" },
  season,
  shadowed,
  state,
  stopped: false,
  title_id: TITLE_ID,
});

const counts = (more: object) => ({
  parts_available: 0,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: 0,
  parts_out_all: 0,
  parts_processing: 0,
  parts_shadowed: 0,
  parts_unreleased: 0,
  ...more,
});

// Season 7: eight held, and the ninth waits on a Shadow choice. Season 10: one episode not out yet.
const seasonSeven = counts({ parts_available: 8, parts_out: 9, parts_out_all: 9, parts_shadowed: 1 });
const seasonTen = counts({ parts_unreleased: 1 });
const titleCounts = counts({ parts_available: 8, parts_out: 9, parts_out_all: 9, parts_shadowed: 1, parts_unreleased: 1 });

const want = {
  added_at: "2026-12-14T09:00:00Z",
  id: "want_saltandharbor000000",
  matched: true,
  progress: {
    available: 8, choosing: 0, downloading: 0, missing: 0, needs_help: 0, parts: 10, processing: 0,
    queued: 0, searching: 0, shadowed: 1, unreleased: 1, wants_better: 0,
  },
  scope: { selection: "all", future: true },
  state: "shadowed",
  title,
};

const summary = { title, bytes: 8_000_000_000, downloads: [], held: true, not_found: 0, resolution: "1080p", unchecked: null, upgrading: false, want_state: "shadowed", ...titleCounts };

const title_get = {
  ...summary,
  file_gone: [],
  jobs: [],
  media_files: [],
  seasons: [
    {
      ...seasonSeven,
      bytes: 8_000_000_000,
      first_out_date: "2013-05-03",
      last_out_date: "2013-05-03",
      parts: Array.from({ length: 9 }, (_, at) => (at < 8 ? part(7, at + 1, "available") : part(7, 9, "searching", true))),
      parts_total: 9,
      season: 7,
    },
    { ...seasonTen, bytes: 0, first_out_date: "2027-03-02", last_out_date: "2027-03-02", parts: [part(10, 1, "unreleased", false, false)], parts_total: 1, season: 10 },
  ],
  upgrades: [],
  want,
};

const titlePage = () =>
  mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [], titles: {} },
  });

const episodesLine = async () => {
  const count = (await titlePage()).find("Episodes", "dt").nextElementSibling;
  assert.ok(count);
  return words(count);
};

// Mutation: `restOf` without `shadowed`: the row reads "8 of 9 episodes in Library".
test("a season with its ninth episode held by a Shadow choice reads 8 of 9 and 1 shadowed", async () => {
  const head = (await titlePage()).find("Season 7", "h2").parentElement;
  assert.equal(words(head?.querySelector(".count") ?? document.body), "8 of 9 episodes in Library · 1 shadowed · 8GB");
});

// Mutation: `restWords` dropping the count its State says: the line loses "1 shadowed".
test("a Shadowed show's Episodes line names its shadowed count beside the State Shadowed", async () => {
  assert.equal(await episodesLine(), "8 of 9 episodes in Library · 1 shadowed · 1 not out yet");
});

// Mutation: the Wants card's total back to `progress.parts`: it reads "8 of 10".
test("an episode not out yet is in neither the Wants card's total nor the Title page's", async () => {
  const wants = await mount(Wants, "/wants", {
    want_list: {
      items: [{ ...want, best_seen: [], choosing: [], last_attempt: null, missed: [], not_searched: null, picked: [], refusals: 0, released: null, search_at: null, searched_at: null, summary }],
      total: 1, next_offset: null, by_state: [{ state: "shadowed", wants: 1 }], open: 1,
    },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  });
  const card = wants.findAll((element) => element.matches(".held-of"));
  assert.equal(card.length, 1);
  assert.equal(words(card[0]), "8 of 9");
  assert.match(await episodesLine(), /^8 of 9 episodes/);
});

// Mutation: the count shown while `base > 0`: it reads "0 of 0".
test("a Want with no episode out yet shows no held count on its Wants card", async () => {
  const unaired = { ...want, progress: { ...want.progress, available: 0, parts: 1, shadowed: 0, unreleased: 1 }, state: "unreleased" };
  const wants = await mount(Wants, "/wants", {
    want_list: {
      items: [{ ...unaired, best_seen: [], choosing: [], last_attempt: null, missed: [], not_searched: null, picked: [], refusals: 0, released: null, search_at: null, searched_at: null, summary }],
      total: 1, next_offset: null, by_state: [{ state: "unreleased", wants: 1 }], open: 1,
    },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  });
  assert.equal(wants.findAll((element) => element.matches(".held-of")).length, 0);
});
