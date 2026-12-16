// node --test scripts/
// #1906: the Add dialog on a held show marks a Profile pick that changes the show's Profile, and
// nothing offers new episodes of a show that has ended.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_hollowmere0000000";
const ids = { imdb_id: null, tmdb_id: null, tvdb_id: 41 };

const part = (number: number, state: string) => ({
  absolute: null, choosing: false, id: `part_e${number}`, name: `Chapter ${number}`, number, out: true, out_date: "2021-03-02",
  queued: false, release_dates: { cinema: null, digital: null, physical: null, air: "2021-03-01" }, season: 1, shadowed: false,
  state, title_id: TITLE_ID,
});
const counts = { parts_available: 2, parts_missing: 0, parts_needs_help: 0, parts_out: 2, parts_out_all: 3, parts_processing: 0, parts_unreleased: 0 };
const file = (number: number) => ({
  added_at: "2026-12-01T10:00:00Z", bytes: 1_000_000_000, headers: null, id: `file_e${number}`, level: null, not_found: false,
  part_ids: [`part_e${number}`], path: `/library/series/Hollowmere/S01E0${number}.mkv`,
  quality: { modifier: null, resolution: "1080p", size: null, source: "web_dl" }, revision: { real: 0, repack: false, version: 1 },
  wants_better: false,
});

// A show found by a scan: two of three episodes held, the third not wanted.
const titleGet = (title: object, files = [file(1), file(2)]) => ({
  ...counts, bytes: 0, downloads: [], file_gone: [], held: files.length > 0, jobs: [], media_files: files, not_found: 0, resolution: null,
  seasons: [{
    ...counts, bytes: 0, first_out_date: "2021-03-02", last_out_date: "2021-03-02", parts: [part(1, "available"), part(2, "available"), part(3, "skipped")],
    parts_total: 3, parts_total_out: 3, season: 1,
  }],
  title: {
    id: TITLE_ID, ids, kind: "show", name: "Hollowmere", needs_pick: false, never_upgrade: false, profile_id: null, removed: false,
    tags: [], year: 2011, status: "continuing", ...title,
  },
  unchecked: null, upgrades: [], upgrading: false, want: null,
});
const lookup = (status: string) => ({
  known: null, media_path_choice: null, media_paths: [], out: [true, true, true], suggested_tags: [], tags: ["show"],
  title: { kind: "show", name: "Hollowmere", year: 2011, ids, status, parts: [1, 2, 3].map((number) => ({ season: 1, number, name: `Chapter ${number}` })) },
});
const profile = (id: string) => ({ choose_after: "1d", description: null, id, item: {}, levels: [], origin: "builtin", tolerance: "10%" });
const profile_list = { new_want_profile_id: "1080p", new_want_users: {}, profiles: [profile("1080p"), profile("4k")], titles: {} };

async function titlePage(title: object, files?: object[]) {
  const status = (title as { status?: string }).status ?? "continuing";
  return mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: titleGet(title, files),
    title_lookup: lookup(status),
    tracker_list: { scripts: [], trackers: [] },
    profile_list,
    placement_explain: { choice: null },
  });
}

const dialog = () => {
  const found = document.querySelector<HTMLElement>("[role=dialog]");
  assert.ok(found, "the Add dialog is open");
  return found;
};

async function openAdd(shown: Awaited<ReturnType<typeof titlePage>>) {
  await shown.click(shown.find("Want", "button"));
  return dialog();
}

// The page has its own Profile select; the dialog's is `#add-profile`.
const pick = () => dialog().querySelector<HTMLSelectElement>("#add-profile")!;
const profileLine = () => words(pick().parentElement!);

// Mutation: `setsProfile` always false: the show with no Profile reads no mark.
test("on a held show with no Profile, the Profile pick reads Sets Profile", async () => {
  const shown = await titlePage({ profile_id: null });
  await openAdd(shown);
  assert.equal(pick().value, "1080p");
  assert.match(profileLine(), /Sets Profile/);
});

// Mutation: `setsProfile` true on any held show: its own Profile reads the mark.
test("on a held show, the mark shows only while the pick differs from its Profile", async () => {
  const shown = await titlePage({ profile_id: "1080p" });
  await openAdd(shown);
  assert.doesNotMatch(profileLine(), /Sets Profile/, "its own Profile changes nothing");
  await shown.choose(pick(), "4k");
  assert.match(profileLine(), /Sets Profile/);
});

// Mutation: TitlePage passing `holdsFiles` true whatever its files: a show holding nothing reads the mark.
test("on a show holding no files, the pick is not marked", async () => {
  const shown = await titlePage({ profile_id: null }, []);
  await openAdd(shown);
  assert.doesNotMatch(profileLine(), /Sets Profile/);
});

// Mutation: `offersNewEpisodes` true for every status: both switches show on the ended show.
test("an ended show offers no new episodes, on its page or in its Add dialog", async () => {
  const running = await titlePage({ status: "continuing" });
  assert.match(running.text(), /Get new episodes/);
  await openAdd(running);
  assert.match(words(dialog()), /New episodes/);

  const ended = await titlePage({ status: "ended" });
  assert.doesNotMatch(ended.text(), /Get new episodes/);
  assert.doesNotMatch(ended.text(), /New episodes/);
  await openAdd(ended);
  assert.doesNotMatch(words(dialog()), /New episodes/);
});
