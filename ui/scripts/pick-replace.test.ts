// pnpm test
// BEHAVIORS.md 1.24: a Take that replaces a running Download asks first, naming both.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_quillmere0000000";
const counts = { parts_available: 0, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2019-01-01",
  queued: false, release_dates: { cinema: null, digital: null, physical: null, air: null }, season: null,
  shadowed: false, state: "downloading", title_id: TITLE_ID, running: "1h50m",
};
const title_get = {
  ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
  seasons: [{ ...counts, bytes: 0, first_out_date: "2019-01-01", last_out_date: "2019-01-01", parts: [part], parts_total: 1, season: null }],
  title: { id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Quillmere", needs_pick: false, never_upgrade: false, profile_id: "hd", removed: false, tags: [], year: 2019 },
  unchecked: null, upgrades: [], upgrading: false, want: null,
};
const RUNNING = "Quillmere.2019.2160p.WEB-DL-X";
const PICK = "Quillmere.2019.1080p.WEB-DL-X";
const row = (name: string, running: boolean) => ({
  best: running, held: false, indexer_id: "juniperbay", name, pickable: !running,
  quality: { resolution: running ? "2160p" : "1080p", source: "web_dl", modifier: null },
  ruled_out: running ? "Running" : null, seeders: 9, size: "8GB",
});

async function picked(running: string | null) {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get,
    release_list: { out: true, releases: [row(RUNNING, true), row(PICK, false)], unsearched: [], terms: [], running_release: running },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    want_search: { jobs: [{ id: "job_1" }], part_ids: [part.id], not_searched: null, widened: [] },
  });
  await page.click(page.find("Pick Release", "button"));
  const take = page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Take" && !(element as HTMLButtonElement).disabled);
  assert.equal(take.length, 1, "the running Release cannot be taken");
  await page.click(take[0]);
  return page;
}

const searched = () => calls.filter((call) => call.name === "want_search" && call.args.release_name === PICK).length;

// Mutation: `choose` ignoring `running`: the Release is taken before the answer.
test("Take over a running Download asks first, naming both, and Replace takes it", async () => {
  const page = await picked(RUNNING);
  assert.equal(searched(), 0, "nothing taken before the answer");
  assert.match(page.text(), new RegExp(`Replace ${RUNNING} with ${PICK}\\?`));
  await page.click(page.find("Replace", "button"));
  assert.equal(searched(), 1);
});

// #1885. Mutation: the row's button only marking the row, as the add dialog's Pick does: nothing is sent.
test("Take with nothing running takes at once", async () => {
  await picked(null);
  assert.equal(searched(), 1);
});
