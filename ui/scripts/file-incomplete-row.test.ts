// pnpm test
// #2905: the Title page marks a file a `file_incomplete` Warning names Incomplete in its row,
// dismissed or not. #2910: one a `file_longer` names reads Longer.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words, type Answers } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_harborglass00000";
const PATH = "Harbor of Glass (2019)/Harbor of Glass (2019).mkv";

const title = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Harbor of Glass", needs_pick: false, locked: true,
  profile_id: null, removed: false, tags: [], year: 2022,
};
const part = {
  absolute: null, choosing: false, id: "part_1", name: null, number: null, out: true, out_date: "2022-10-07", queued: false,
  release_dates: { cinema: null, digital: "2022-10-07", physical: null, air: null }, season: null, shadowed: false, state: "available", title_id: TITLE_ID,
};
const warning = {
  id: "warning_short", kind: "file_incomplete", title, parts: [part], paths: [PATH], reason: "20 of 120 min", answers: [], message: "",
  raised_at: "2026-12-15T00:00:00Z", titles: [], want_id: null, title_want: null,
  dismissed: { at: "2026-12-15T01:00:00Z", by: null },
};
const want = {
  added_at: "2026-12-14T09:00:00Z", id: "want_harborglass0000", matched: true,
  progress: { available: 1, choosing: 0, downloading: 0, missing: 0, needs_help: 0, parts: 1, processing: 0 },
  scope: { selection: "all", specials: true, future: true }, state: "available", title,
};
const file = (unchecked: string | null) => ({
  id: "file_1", part_id: "part_1", media_path_id: "films", path: PATH, bytes: 1_620_000_000,
  quality: { resolution: "1080p", source: "web_dl", modifier: null }, revision: { version: 1, real: 0 }, added_at: "2026-12-15T00:00:00Z",
  unchecked, declared_bytes: unchecked ? 6_000_000_000 : null, header: {}, not_found: false,
});

function answers(unchecked: string | null, warnings: unknown[], longer: unknown[] = []): Answers {
  const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
  const seasons = [{ ...counts, bytes: 0, first_out_date: "2022-10-07", last_out_date: "2022-10-07", parts: [part], parts_total: 1, season: null }];
  const summary = { ...counts, bytes: 0, downloads: [], held: true, not_found: 0, resolution: "1080p", title, unchecked, upgrading: false, want_state: null };
  return {
    title_get: { ...summary, file_gone: [], file_incomplete: warnings, file_longer: longer, jobs: [], media_files: [file(unchecked)], seasons, upgrades: [], want },
    warning_list: { items: [], total: 0, next_offset: null },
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

const row = async (served: Answers) => {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, served);
  const found = page.findAll((element) => element.classList.contains("file-path"));
  assert.equal(found.length, 1);
  return words(found[0]);
};

// Mutation: `Files` leaving out the `short` mark: the row reads only the path.
test("a short file whose Warning was dismissed reads Incomplete in its row", async () => {
  assert.equal(await row(answers(null, [warning])), `${PATH} Incomplete`);
});

// Mutation: marking every file whatever the Warning's paths: this row gets it.
test("a file no Warning names reads no Incomplete", async () => {
  assert.equal(await row(answers(null, [])), PATH);
  assert.equal(await row(answers(null, [{ ...warning, paths: ["Other (2020)/Other.mkv"] }])), PATH);
});

// Mutation: dropping `!file.unchecked`: the cut-short row reads Incomplete as well.
test("a cut-short file is not marked twice", async () => {
  const served = answers("cut_short", [warning]);
  assert.equal(await row(served), PATH);
});

// Mutation: `Files` leaving out the `long` mark: the row reads only the path.
test("a film a file_longer names reads Longer in its row", async () => {
  const longer = { ...warning, id: "warning_long", kind: "file_longer", reason: "60 min listed, 95 min found" };
  assert.equal(await row(answers(null, [], [longer])), `${PATH} Longer`);
});
