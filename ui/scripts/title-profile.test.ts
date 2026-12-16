// node --test scripts/
// #1802: a Title's page names its Profile and keeps never upgrade a switch of its own.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, type Answers } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_quillmere0000000";
const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2019-01-01",
  queued: false, release_dates: { cinema: null, digital: null, physical: null, air: null }, season: null,
  shadowed: false, state: "available", title_id: TITLE_ID, running: "1h50m",
};
const titleGet = (title: object) => ({
  ...counts, bytes: 0, downloads: [], file_gone: [], held: true, jobs: [], media_files: [], not_found: 0, resolution: null,
  seasons: [{ ...counts, bytes: 0, first_out_date: "2019-01-01", last_out_date: "2019-01-01", parts: [part], parts_total: 1, parts_total_out: 1, season: null }],
  title: { id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Quillmere", needs_pick: false, never_upgrade: false, profile_id: null, removed: false, tags: [], year: 2019, ...title },
  unchecked: null, upgrades: [], upgrading: false, want: null,
});
const profile = (id: string, origin = "builtin") => ({ choose_after: "1d", description: null, id, item: {}, levels: [], origin, tolerance: "10%" });
const profile_list = { new_want_profile_id: "any", new_want_users: {}, profiles: [profile("1080p"), profile("4k"), profile("everyday", "config")], titles: {} };

async function page(title: object, answers: Answers = { profile_list }) {
  return mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: titleGet(title),
    tracker_list: { scripts: [], trackers: [] },
    title_set: (args: Record<string, unknown>) => ({ title: titleGet({ ...title, ...args }).title, change: null, jobs: [], not_searched: null }),
    ...answers,
  });
}

const options = (select: HTMLSelectElement) => [...select.options].map((option) => option.textContent);
// #1951: the page polls job_list, which can land after a title_set.
const lastSet = () => calls.findLast((call) => call.name === "title_set");

test("a Title that never upgrades names its Profile and its switch is on", async () => {
  const shown = await page({ profile_id: "1080p", never_upgrade: true });
  const select = shown.find<HTMLSelectElement>("Profile", "select");
  assert.equal(select.value, "1080p");
  assert.deepEqual(options(select), ["1080p", "4k", "everyday"]);
  assert.equal(select.getAttribute("aria-invalid"), null, "no error on a valid value");
  const never = shown.find("Never upgrade", "button");
  assert.equal(never.getAttribute("aria-checked"), "true");

  await shown.choose(select, "4k");
  assert.deepEqual(lastSet(), { name: "title_set", args: { title_id: TITLE_ID, profile_id: "4k" } });
  await shown.click(never);
  assert.deepEqual(lastSet(), { name: "title_set", args: { title_id: TITLE_ID, never_upgrade: false } });
});

test("a Title with no Profile reads None and offers every Profile", async () => {
  const shown = await page({ profile_id: null, never_upgrade: true });
  const select = shown.find<HTMLSelectElement>("Profile", "select");
  assert.equal(select.value, "");
  assert.deepEqual(options(select), ["None", "1080p", "4k", "everyday"]);
});

test("a Profile from Config is named, and one gone from Config stays listed", async () => {
  const config = await page({ profile_id: "everyday" });
  assert.equal(config.find<HTMLSelectElement>("Profile", "select").value, "everyday");
  const gone = await page({ profile_id: "retired" });
  const select = gone.find<HTMLSelectElement>("Profile", "select");
  assert.equal(select.value, "retired");
  assert.deepEqual(options(select), ["retired", "1080p", "4k", "everyday"]);
  assert.equal(gone.find("Never upgrade", "button").getAttribute("aria-checked"), "false");
});

test("a Profile list that fails to load keeps the Profile's name and says why", async () => {
  const shown = await page({ profile_id: "1080p" }, {});
  const select = shown.find<HTMLSelectElement>("Profile", "select");
  assert.equal(select.value, "1080p");
  assert.equal(select.getAttribute("aria-invalid"), "true");
  assert.ok(select.disabled);
  assert.match(shown.text(), /No answer for profile_list/);
});
