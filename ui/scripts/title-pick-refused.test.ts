// node --test scripts/
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, words } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_quillmere0000000";
const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2019-01-01",
  queued: false, release_dates: { cinema: null, digital: null, physical: null, air: null }, season: null,
  shadowed: false, state: "available", title_id: TITLE_ID, running: "1h50m",
};
const title_get = {
  ...counts, bytes: 0, downloads: [], file_gone: [], held: true, jobs: [], media_files: [], not_found: 0, resolution: null,
  seasons: [{ ...counts, bytes: 0, first_out_date: "2019-01-01", last_out_date: "2019-01-01", parts: [part], parts_total: 1, parts_total_out: 1, season: null }],
  title: { id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Quillmere", needs_pick: false, never_upgrade: false, profile_id: "hd", removed: false, tags: [], year: 2019 },
  unchecked: null, upgrades: [], upgrading: false, want: null,
};
const RELEASE = "Quillmere.2019.2160p.WEB-DL-X";
const release_list = {
  out: true,
  releases: [{ best: true, held: false, indexer_id: "juniperbay", name: RELEASE, pickable: true, quality: { resolution: "2160p", source: "web_dl", modifier: null }, ruled_out: null, seeders: 9, size: "20GB" }],
  unsearched: [],
};
const job = { id: "job_1", title_id: TITLE_ID, state: "searching" };

/** The Title page after Pick release, Pick and Take, with `want_search` answering `answer`. */
async function take(answer: unknown) {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get,
    release_list,
    tracker_list: { scripts: [], trackers: [] },
    want_search: (args: Record<string, unknown>) => (args.plan ? { jobs: [], part_ids: [], not_searched: null } : answer),
  });
  await page.click(page.find("Pick release", "button"));
  await page.click(page.find("Pick", "button"));
  await page.click(page.find("Take", "button"));
  assert.ok(calls.some((c) => c.name === "want_search" && c.args.release_name === RELEASE));
  return page;
}

const takeShown = (page: Awaited<ReturnType<typeof take>>) =>
  page.findAll((element) => element.tagName === "BUTTON" && words(element) === "Take").length > 0;

test("a Take on a Title's page that starts nothing says why", async () => {
  const page = await take({ jobs: [], part_ids: [], not_searched: "read_only" });
  assert.match(page.text(), /Read-only/, "the refusal is shown");
  assert.ok(takeShown(page), "the panel stays open");
});

test("a Take refused for no Tracker says No Tracker", async () => {
  const page = await take({ jobs: [], part_ids: [], not_searched: "no_tracker" });
  assert.match(page.text(), /No Tracker/);
  assert.ok(takeShown(page));
});

test("a Take that starts a Job closes the panel", async () => {
  const page = await take({ jobs: [job], part_ids: ["part_film"], not_searched: null });
  assert.ok(!takeShown(page), "the panel closed");
  assert.doesNotMatch(page.text(), /Read-only|No Tracker|No place/);
});
