// node --test scripts/
// #1477: a show's Downloads panel lists them as its seasons below: newest first, Specials last.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { all, done, load, mount, words } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_wrenfield00000000";

const part = (season: number, number: number) => ({
  absolute: null,
  choosing: false,
  id: `part_s${season}e${number}`,
  name: null,
  number,
  out: true,
  out_date: "2020-01-01",
  queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: "2020-01-01" },
  season,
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

const season = (number: number) => ({
  ...counts,
  bytes: 0,
  first_out_date: "2020-01-01",
  last_out_date: "2020-01-01",
  parts: [part(number, 1), part(number, 2)],
  parts_total: 2,
  parts_total_out: 2,
  season: number,
});

const download = (season: number) => ({
  bytes: 1_000_000_000,
  bytes_done: 0,
  bytes_downloaded: null,
  bytes_per_second: null,
  bytes_uploaded: null,
  client_download_id: `hash${season}`,
  leechers: null,
  message: null,
  part_ids: [`part_s${season}e1`, `part_s${season}e2`],
  progress: 0,
  ratio: null,
  reported_at: "2026-12-14T10:00:00Z",
  reported_state: null,
  seconds_left: null,
  seeders: null,
  state: "queued",
  stuck: null,
  upload_bytes_per_second: null,
});

const title_get = {
  ...counts,
  bytes: 0,
  // Served in episode order, as `title_get` gives them.
  downloads: [0, 1, 2, 3].map(download),
  file_gone: [],
  held: false,
  jobs: [],
  media_files: [],
  not_found: 0,
  resolution: null,
  seasons: [0, 1, 2, 3].map(season),
  title: {
    id: TITLE_ID,
    ids: { imdb_id: null, tmdb_id: 1, tvdb_id: null },
    kind: "show",
    name: "Wrenfield",
    needs_pick: false,
    never_upgrade: false,
    profile_id: null,
    removed: false,
    tags: [],
    year: 2020,
  },
  unchecked: null,
  upgrades: [],
  upgrading: false,
  want: null,
};

const Page = () => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} });

// Mutation: the panel maps `downloads` as served: Specials come first and the test fails.
test("the Downloads panel lists the newest season first and Specials last", async () => {
  const page = await mount(Page, `/titles/${TITLE_ID}`, { title_get });
  const panel = page.find("Downloads", "h2").parentElement;
  assert.ok(panel);
  const rows = all(panel, (element) => element.tagName === "B").map(words);
  assert.deepEqual(rows, ["S03E01–E02", "S02E01–E02", "S01E01–E02", "S00E01–E02"]);
});

const want = {
  added_at: "2026-12-14T09:00:00Z",
  id: "want_wrenfield000000000",
  matched: true,
  progress: { available: 0, choosing: 0, downloading: 8, missing: 0, needs_help: 0, parts: 8, processing: 0 },
  scope: { selection: "all", specials: true, future: true },
  state: "downloading",
  title: title_get.title,
};

// #1863. Mutation: the Title page leaving out `CancelWant`, or counting with a bare unit: a check fails.
test("a Title's open Want can be canceled there, and its count says episodes", async () => {
  const page = await mount(Page, `/titles/${TITLE_ID}`, { title_get: { ...title_get, want } });
  page.find("Cancel want…", "button");
  const count = page.find("Episodes", "dt").nextElementSibling;
  assert.ok(count);
  assert.match(words(count), /^0 of 2 episodes in library/);
});

// Mutation: `offers` giving a canceled Want "cancel": Cancel want shows.
test("a canceled Want offers no Cancel want on its Title's page", async () => {
  const canceled = { ...want, state: "canceled", scope: { selection: { seasons: [], parts: [] }, future: false } };
  const page = await mount(Page, `/titles/${TITLE_ID}`, { title_get: { ...title_get, downloads: [], want: canceled } });
  assert.equal(page.findAll((element) => words(element) === "Cancel want…").length, 0);
});

// #1903: title_get serves no `want_state` for a held Title's canceled Want.
// Mutation: `Facts` reading `props.want` whole: the head reads Canceled.
test("#1903: a held show with a canceled Want reads what it holds on its page head", async () => {
  const canceled = { ...want, state: "canceled", scope: { selection: { seasons: [], parts: [] }, future: false } };
  const held = { ...counts, parts_available: 2 };
  const heldSeason = { ...season(1), ...held, parts: [1, 2].map((n) => ({ ...part(1, n), state: "available" })) };
  const answer = { ...title_get, ...held, held: true, downloads: [], seasons: [heldSeason], want: canceled, want_state: null };
  const page = await mount(Page, `/titles/${TITLE_ID}`, { title_get: answer });
  const state = page.find("State", "dt").nextElementSibling;
  const count = page.find("Episodes", "dt").nextElementSibling;
  assert.ok(state && count);
  assert.equal(words(state), "In library");
  assert.equal(words(count), "2 of 2 episodes");
});
