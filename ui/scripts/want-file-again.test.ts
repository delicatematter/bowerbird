// pnpm test
// #2251: a held file that never finished, on a Title nobody wants, offers Want it again on its
// Warning's row and beside the file on the Title page.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, type Answers } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { Warnings } = await load<{ Warnings: ComponentType }>("pages/Warnings.tsx");

const TITLE_ID = "title_lantern0000000000";

const title = (kind: "film" | "show") => ({
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind, name: "Paper Lantern", needs_pick: false, never_upgrade: true,
  profile_id: null, removed: false, tags: [], year: 2011,
});

const part = (kind: "film" | "show", number: number) => ({
  absolute: null, choosing: false, id: `part_${number}`, name: null, number: kind === "show" ? number : null, out: true, out_date: "2011-05-01",
  queued: false, release_dates: { cinema: null, digital: "2011-05-01", physical: null, air: null }, season: kind === "show" ? 1 : null,
  shadowed: false, state: "available", title_id: TITLE_ID,
});

/** The scan's Warning about `part_2`'s file: `want` while that Part is held unwanted. */
const incomplete = (kind: "film" | "show", answers: string[]) => ({
  id: "warning_short", kind: "file_incomplete", title: title(kind), parts: [part(kind, 2)], paths: ["Paper Lantern (2011)/Paper Lantern (2011).mkv"],
  reason: "770MB of 6GB", answers, message: "", raised_at: "2026-12-16T00:00:00Z", titles: [], want_id: null, title_want: null,
});

const file = (number: number) => ({
  id: `file_${number}`, part_id: `part_${number}`, media_path_id: "films", path: `Paper Lantern (2011)/S01E0${number}.mkv`, bytes: 770_000_000,
  quality: { resolution: "1080p", source: "web_dl", modifier: null }, revision: { version: 1, real: 0 }, added_at: "2026-12-16T00:00:00Z",
  unchecked: number === 2 ? "cut_short" : null, declared_bytes: number === 2 ? 6_000_000_000 : null, header: {}, not_found: false,
});

function answers(kind: "film" | "show", warningAnswers: string[]): Answers {
  const numbers = kind === "show" ? [1, 2] : [2];
  const counts = { parts_available: numbers.length, parts_missing: 0, parts_needs_help: 0, parts_out: numbers.length, parts_out_all: numbers.length, parts_processing: 0, parts_unreleased: 0 };
  const seasons = [{ ...counts, bytes: 0, first_out_date: "2011-05-01", last_out_date: "2011-05-01", parts: numbers.map((n) => part(kind, n)), parts_total: numbers.length, season: kind === "show" ? 1 : null }];
  const summary = { ...counts, bytes: 0, downloads: [], held: true, not_found: 0, resolution: "1080p", title: title(kind), unchecked: "cut_short", upgrading: false, want_state: null };
  return {
    title_get: { ...summary, file_gone: [], file_incomplete: [incomplete(kind, warningAnswers)], jobs: [], media_files: numbers.map(file), seasons, upgrades: [], want: null },
    warning_list: (args: Record<string, unknown>) =>
      args.dismissed ? { items: [], total: 0, next_offset: null } : { items: [incomplete(kind, warningAnswers)], total: 1, next_offset: null },
    warning_answer: { warning: incomplete(kind, warningAnswers), want_id: "want_1", title_removed: false, jobs: [], not_searched: null },
    match_attempt_list: { items: [], total: 0, next_offset: null },
    library_unmatched: { items: [], total: 0, next_offset: null },
    job_list: { items: [], total: 0, next_offset: null },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [], titles: {} },
    placement_explain: { choice: null },
    media_path_list: { held: { bytes: 0, files: 1, titles: 1 }, media_paths: [], tags: [] },
    config_list: { kinds: [] },
  };
}

const sent = () => calls.filter((call) => call.name === "warning_answer").map((call) => call.args);
const WANTED = { warning_id: "warning_short", answer: "want" };

// Mutation: `needsProfile` for every kind: the click opens the Profile pick and sends nothing.
test("an imported film's broken file is wanted again from its Warning in one click", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers("film", ["want"]));
  await page.click(page.find("Want it again", "BUTTON"));
  assert.deepEqual(sent(), [WANTED]);
});

// Mutation: `FilmWantAgain` left out of Facts: no button on the Title page.
test("an imported film's broken file is wanted again from its Title page", async () => {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers("film", ["want"]));
  await page.click(page.find("Want it again", "BUTTON"));
  assert.deepEqual(sent(), [WANTED]);
});

// Mutation: `EpisodeWantAgain` drawn for every held episode: S01E01 has one too.
test("only the broken episode of a show offers Want it again", async () => {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers("show", ["want"]));
  assert.throws(() => page.find("Want it again S01E01", "BUTTON"));
  await page.click(page.find("Want it again S01E02", "BUTTON"));
  assert.deepEqual(sent(), [WANTED]);
});

// Mutation: `wantableAgain` ignoring `answers`: the Title page offers it again once wanted.
test("a broken file already wanted again offers nothing more", async () => {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers("film", []));
  assert.throws(() => page.find("Want it again", "BUTTON"));
});

// #2619: the server offers no `want` on a Title with no match (`a_broken_file_on_a_title_with_no_match_offers_no_want_it_again`).
// Mutation: `wantableAgain` ignoring `answers`: the No match film offers it.
test("a No match Title has no Want it again", async () => {
  const served = answers("film", []);
  const unmatched = { ...title("film"), ids: { imdb_id: null, tmdb_id: null, tvdb_id: null } };
  served.title_get = { ...(served.title_get as object), title: unmatched };
  served.match_attempt_list = {
    items: [{
      attempted_at: "2026-12-16T00:00:00Z", attempts: 1, candidates: [], file: null, kind: "film", name: "Paper Lantern", not_found: true,
      reason: "", title_id: TITLE_ID, want_id: null, year: 2011,
    }],
    total: 1,
    next_offset: null,
  };
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, served);
  assert.match(page.text(), /No match/);
  assert.throws(() => page.find("Want it again", "BUTTON"));
});
