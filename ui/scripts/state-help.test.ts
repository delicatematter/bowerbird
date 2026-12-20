// pnpm test
// #2017: a state's help names the cause the server sends, not a fixed guess.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, type Page } from "./page.ts";
import { HINTS } from "../src/hints.ts";

after(done);

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const WANT_ID = "want_wrenfield00000000";
const TITLE_ID = "title_wrenfield00000000";

const film = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 1, tvdb_id: null }, kind: "film", name: "Wrenfield", needs_pick: false,
  locked: false, profile_id: "uhd", removed: false, tags: [], year: 2021,
};
const show = { ...film, kind: "show", ids: { imdb_id: null, tmdb_id: null, tvdb_id: 1 } };
const counts = {
  parts_available: 0, parts_missing: 0, parts_needs_help: 1, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0,
};
const part = (id: string, state: string, season: number | null = null, number: number | null = null) => ({
  absolute: null, choosing: false, id, name: null, number, out: true, out_date: "2021-01-01", queued: false,
  release_dates: { cinema: null, digital: "2021-01-01", physical: null, air: null }, season, shadowed: false, state,
  title_id: TITLE_ID,
});
const titleGet = (title: object, more: object = {}) => ({
  ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
  seasons: [], title, unchecked: null, upgrades: [], upgrading: false, want: null, ...more,
});
const fromJob = (part_ids: string[], reason: string) => ({ part_ids, cause: { from: "job", reason } });

function wantPage(title: object, parts: object[], needs_help: object[]) {
  const needing = parts.filter((p) => (p as { state: string }).state === "needs_help").map((p) => (p as { id: string }).id);
  return mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, {
    want_get: {
      needs_help,
      seasons: [{ ...counts, parts, season: null }],
      want: {
        added_at: "2026-12-14T09:00:00Z", choosing: [], id: WANT_ID, matched: true, missed: [], not_searched: null, picked: needing,
        progress: { available: 0, choosing: 0, downloading: 0, missing: 0, needs_help: needing.length, parts: parts.length, processing: 0 },
        refusals: 0, scope: { selection: "all", specials: false, future: false }, state: "needs_help", title,
      },
    },
    title_get: titleGet(title),
    warning_list: { items: [], total: 0, next_offset: null },
    refusal_list: { refusals: [], seeding: [] },
  });
}

const panel = (page: Page) => page.find("Needs help", "h2").parentElement?.textContent ?? "";

/** The tip behind a help mark, found by the thing it is about. */
function tip(page: Page, about: string): string {
  const mark = page.find(`About ${about}`, "button");
  return document.getElementById(mark.getAttribute("aria-describedby") ?? "")?.textContent ?? "";
}

// Mutation: drop the cause list from `NeedsHelp`: the panel reads only its button.
test("a picked download that never started reads its cause in the Needs help panel", async () => {
  const page = await wantPage(film, [part("part_film", "needs_help")], [fromJob(["part_film"], "did not start in 12 min")]);
  assert.match(panel(page), /^Needs help\s*did not start in 12 min\s*Best Release$/);
  assert.equal(tip(page, "Needs help"), HINTS["want.needs_help"]);
});

// Mutation: read the episodes of the first cause on every line: E02 reads S01E01, S01E03.
test("each episode reads the cause want_get names, one line per cause", async () => {
  const parts = [part("part_e1", "needs_help", 1, 1), part("part_e2", "needs_help", 1, 2), part("part_e3", "needs_help", 1, 3)];
  const page = await wantPage(show, parts, [
    fromJob(["part_e1", "part_e3"], "did not start in 12 min"),
    fromJob(["part_e2"], "the download client refused it"),
  ]);
  const text = panel(page);
  assert.match(text, /S01E01, S01E03 · did not start in 12 min/);
  assert.match(text, /S01E02 · the download client refused it/);
});

// #2061. Mutation: return null from `NeedsHelp` when no Part is `needs_help`: a Want whose one
// gone episode is all that needs help shows no panel.
test("an episode whose file is gone reads File gone, with no Try again", async () => {
  const parts = [part("part_e1", "available", 1, 1), part("part_e2", "skipped", 1, 2)];
  const gone = { part_ids: ["part_e2"], cause: { from: "file_gone", warning_id: "warning_1" } };
  const page = await wantPage(show, parts, [gone]);
  assert.match(panel(page), /^Needs help\s*S01E02 · File gone$/);
});

// #1884. Mutation: put back `${episodes} · ` before the cause: the line ends on a separator.
test("a cause with no words reads its episodes alone, never ending on a separator", async () => {
  const page = await wantPage(show, [part("part_e1", "needs_help", 1, 1)], [fromJob(["part_e1"], "")]);
  const causes = [...document.querySelectorAll(".causes li")].map((line) => line.textContent);
  assert.deepEqual(causes, ["S01E01"]);
});

// Mutation: put back the fixed "No level" behind the Upgrade mark: the tip reads it.
test("a held film that meets no Level reads why behind its Upgrade mark", async () => {
  const file = {
    added_at: "2026-12-01T10:00:00Z", bytes: 4_000_000_000, id: "file_1", level: null, media_path_id: "movies",
    part_id: "part_film", path: "Wrenfield (2021)/Wrenfield (2021).mkv", piece: null,
    quality: { resolution: "720p", source: "web_dl", codec: null, size: null },
    revision: { version: 1, repack: false }, unchecked: null, unmet: "no Level for 720p", wants_better: true,
  };
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: titleGet(film, { ...counts, parts_available: 1, parts_needs_help: 0, held: true, media_files: [file] }),
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { new_want_profile_id: "any", new_want_users: {}, profiles: [], titles: {} },
  });
  assert.equal(tip(page, "Upgrade"), "No Level for 720p");
});

// #2437: a Feed or an ask still brings a better copy of a done film (BEHAVIORS 2.6).
test("a done film whose file meets no Level reads In Library, and Upgrade beside its Profile", async () => {
  const file = {
    added_at: "2026-12-01T10:00:00Z", bytes: 2_000_000_000, id: "file_1", level: null, media_path_id: "movies",
    part_id: "part_film", path: "Wrenfield (2021)/Wrenfield (2021).mkv", piece: null,
    quality: { resolution: "480p", source: "web_dl", codec: null, size: null },
    revision: { version: 1, repack: false }, unchecked: null, unmet: "no Level for 480p", wants_better: true,
  };
  const progress = { available: 1, choosing: 0, downloading: 0, missing: 0, needs_help: 0, parts: 1, processing: 0, wants_better: 1 };
  const want = {
    added_at: "2026-12-01T09:00:00Z", choosing: [], id: WANT_ID, matched: true, missed: [], not_searched: null, picked: [],
    progress, refusals: 0, scope: { selection: "all", specials: false, future: false }, state: "available", title: film,
  };
  const held = { ...counts, parts_available: 1, parts_needs_help: 0, held: true, media_files: [file], want, want_state: "available" };
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: titleGet(film, held),
    want_get: { needs_help: [], seasons: [{ ...counts, parts: [part("part_film", "available")], season: null }], want },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { new_want_profile_id: "any", new_want_users: {}, profiles: [], titles: {} },
  });
  assert.equal(tip(page, "In Library"), HINTS["want.available"]);
  assert.equal(tip(page, "Upgrade"), "No Level for 480p");
});
