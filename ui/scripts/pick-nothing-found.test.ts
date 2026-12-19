// pnpm test
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_quillmere0000000";
const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2019-01-01",
  queued: false, release_dates: { cinema: null, digital: null, physical: null, air: null }, season: null,
  shadowed: false, state: "missing", title_id: TITLE_ID, running: "1h50m",
};
const title_get = {
  ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
  seasons: [{ ...counts, bytes: 0, first_out_date: "2019-01-01", last_out_date: "2019-01-01", parts: [part], parts_total: 1, season: null }],
  title: { id: TITLE_ID, ids: { imdb_id: "tt0000001", tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Quillmere", needs_pick: false, locked: false, profile_id: "hd", removed: false, tags: [], year: 2019 },
  unchecked: null, upgrades: [], upgrading: false, want: null,
};
const tracker = { id: "juniperbay", name: "Juniper Bay" };

async function picked(release_list: unknown) {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get,
    release_list,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [tracker] },
  });
  await page.click(page.find("Pick Release", "button"));
  return page.text();
}

// Mutation: ReleasePicker draws no terms line: the "Asked" match fails.
test("Pick Release that finds nothing says what each Tracker was asked (#1856)", async () => {
  const text = await picked({ out: true, releases: [], unsearched: [], terms: [{ indexer_id: "juniperbay", terms: "tt0000001", releases: 0 }] });
  assert.match(text, /Nothing found/);
  assert.match(text, /Asked Juniper Bay tt0000001 · 0 Releases/);
});

test("Pick Release that finds something does not say what was asked", async () => {
  const release = { best: true, held: false, indexer_id: "juniperbay", name: "Quillmere.2019.1080p.WEB-DL-X", pickable: true, quality: { resolution: "1080p", source: "web_dl", modifier: null }, ruled_out: null, seeders: 9, size: "4GB" };
  const text = await picked({ out: true, releases: [release], unsearched: [], terms: [] });
  assert.doesNotMatch(text, /Asked/);
});
