// pnpm test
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
  seasons: [{ ...counts, bytes: 0, first_out_date: "2019-01-01", last_out_date: "2019-01-01", parts: [part], parts_total: 1, season: null }],
  title: { id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Quillmere", needs_pick: false, never_upgrade: false, profile_id: null, removed: false, tags: [], year: 2019, ...title },
  unchecked: null, upgrades: [], upgrading: false, want: null,
});
const profile = (id: string, origin = "builtin") => ({ choose_after: "1d", description: null, id, item: {}, levels: [], origin, tolerance: "20%" });
const profile_list = { new_want_profile_id: "any", new_want_users: {}, profiles: [profile("1080p"), profile("4k"), profile("everyday", "config")], titles: {} };

async function page(title: object, answers: Answers = { profile_list }) {
  return mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: titleGet(title),
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    title_set: (args: Record<string, unknown>) => ({ title: titleGet({ ...title, ...args }).title, change: null, jobs: [], not_searched: null }),
    ...answers,
  });
}

const sets = () => calls.filter((call) => call.name === "title_set").map((call) => call.args);
const options = (select: HTMLSelectElement) => [...select.options].map((option) => option.textContent);

test("a Title that never upgrades names its Profile and its switch is on", async () => {
  const shown = await page({ profile_id: "1080p", never_upgrade: true });
  const select = shown.find<HTMLSelectElement>("Profile", "select");
  assert.equal(select.value, "1080p");
  assert.deepEqual(options(select), ["None", "1080p", "4k", "everyday"]);
  assert.equal(select.getAttribute("aria-invalid"), null, "no error on a valid value");
  const never = shown.find("Never upgrade", "button");
  assert.equal(never.getAttribute("aria-checked"), "true");

  await shown.choose(select, "4k");
  assert.deepEqual(sets(), [{ title_id: TITLE_ID, profile_id: "4k" }]);
  await shown.click(never);
  assert.deepEqual(sets(), [{ title_id: TITLE_ID, profile_id: "4k" }, { title_id: TITLE_ID, never_upgrade: false }]);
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
  assert.deepEqual(options(select), ["None", "retired", "1080p", "4k", "everyday"]);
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

// #2619: None stays a choice on a held Title given a Profile, and picking it sends null (BEHAVIORS 2.17).
test("None can be chosen again on a held Title", async () => {
  const shown = await page({ profile_id: "4k" });
  const select = shown.find<HTMLSelectElement>("Profile", "select");
  assert.deepEqual(options(select), ["None", "1080p", "4k", "everyday"]);
  await shown.choose(select, "");
  assert.deepEqual(sets(), [{ title_id: TITLE_ID, profile_id: null }]);
});

test("a Title holding no file offers no None beside its Profile", async () => {
  const shown = await page({ profile_id: "4k" }, { profile_list, title_get: { ...titleGet({ profile_id: "4k" }), parts_available: 0 } });
  assert.deepEqual(options(shown.find<HTMLSelectElement>("Profile", "select")), ["1080p", "4k", "everyday"]);
});

// #2619: 34 subtitle tracks read one line per format, not a row each.
// Mutation: `trackLines` pushing a line per subtitle track: 34 Subtitles rows.
test("a file with 34 subtitle tracks draws at most one line per kind", async () => {
  const languages = ["en", "fr", "de", "es", "es-419", "pt", "pt-BR", "it", "nl", "sv", "no", "da", "fi", "pl", "cs", "hu", "ro"];
  const subtitles = [...languages, ...languages].map((language) => ({ format: "srt", language }));
  const file = {
    id: "file_1", part_id: "part_film", media_path_id: "films", path: "Quillmere (2019)/Quillmere (2019).mkv", bytes: 4_000_000_000,
    quality: { resolution: "1080p", source: "web_dl", modifier: null }, revision: { version: 1, real: 0 }, added_at: "2026-12-16T00:00:00Z",
    unchecked: null, header: {}, not_found: false,
    tracks: { video: { codec: "h264" }, audio: [{ codec: "eac3", channels: 6, language: "en" }], subtitles },
  };
  assert.equal(subtitles.length, 34);
  const shown = await page({ profile_id: null }, { profile_list, title_get: { ...titleGet({ profile_id: null }), media_files: [file] } });
  const kinds = shown.findAll((element) => element.matches(".file-track .muted")).map((cell) => cell.textContent);
  assert.deepEqual(kinds, ["Video", "Audio", "Subtitles"]);
  assert.match(shown.text(), /SRT · English, French, German, Spanish, Latin American Spanish/);
});
