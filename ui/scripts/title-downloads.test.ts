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
