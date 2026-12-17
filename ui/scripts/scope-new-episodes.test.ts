// pnpm test
// #2428: Change episodes on an existing Want names a switch of New episodes, which moves no Part,
// from the plan's `change`; switched back, the plan has no change and the line reads No change.
import assert from "node:assert/strict";
import { after, mock, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, settle, stopped, type Page } from "./page.ts";

after(done);

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");

const WANT_ID = "want_quietharbor000000";
const TITLE_ID = "title_quietharbor00000";

const title = {
  id: TITLE_ID,
  ids: { imdb_id: null, tmdb_id: 9, tvdb_id: null },
  kind: "show",
  name: "Quiet Harbor",
  needs_pick: false,
  never_upgrade: false,
  profile_id: "hd",
  removed: false,
  tags: [],
  year: 2021,
};

const part = (number: number) => ({
  absolute: null,
  choosing: false,
  id: `part_qh_s1e${number}`,
  name: `Chapter ${number}`,
  number,
  out: true,
  out_date: "2021-03-02",
  queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: "2021-03-01" },
  season: 1,
  shadowed: false,
  state: "missing",
  title_id: TITLE_ID,
});

const counts = { parts_available: 0, parts_missing: 2, parts_needs_help: 0, parts_processing: 0, parts_unreleased: 0 };

const want = (scope: object) => ({
  added_at: "2026-12-14T09:00:00Z",
  choosing: [],
  id: WANT_ID,
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 0, missing: 2, needs_help: 0, parts: 2, processing: 0 },
  refusals: 0,
  scope,
  state: "missing",
  title,
});

const seasonOne = { seasons: [1], parts: [] };

const title_get = (scope: object) => ({
  ...counts,
  bytes: 0,
  downloads: [],
  file_gone: [],
  held: false,
  jobs: [],
  media_files: [],
  not_found: 0,
  parts_out: 2,
  parts_out_all: 2,
  resolution: null,
  seasons: [
    {
      ...counts,
      bytes: 0,
      first_out_date: "2021-03-02",
      last_out_date: "2021-03-02",
      parts: [part(1), part(2)],
      parts_out: 2,
      parts_out_all: 2,
      parts_total: 2,
      season: 1,
    },
  ],
  title,
  unchecked: null,
  upgrades: [],
  upgrading: false,
  want: want(scope),
  want_state: "missing",
});

const asked = { selection: { seasons: [], parts: [{ season: 1, number: 1 }] }, specials: false, future: true };

// As the engine plans: no Part moves, and `change` is null only for the Scope the Want has.
const want_rescope = (args: Record<string, unknown>) => ({
  applied: false,
  change: JSON.stringify(args.scope) === JSON.stringify(asked) ? null : "scope changed",
  fulfilled: false,
  skipped: [],
  unskipped: [],
  want: want(args.scope as object),
});

/** Clicks New episodes and lets the editor's paused plan come back. */
async function switchNewEpisodes(page: Page) {
  await stopped(page.click(page.find("New episodes", "button")));
  mock.timers.tick(200);
  await stopped(settle());
}

// Mutation: `existing.future !== existing.wasFuture` dropped from ScopePreview's moves: the line reads "Saving wants S01E01".
// Mutation: `changed: true` in ScopeEditor: switched back on, the line reads a change.
test("New episodes switched off then on reads the change, then No change", async () => {
  const page = await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, {
    want_get: { needs_help: [], seasons: title_get(asked).seasons, want: want(asked) },
    title_get: title_get(asked),
    warning_list: { items: [], total: 0, next_offset: null },
    want_rescope,
  });
  // The editor plans after a pause; mocked, so a loaded machine cannot outlast it.
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    await stopped(page.click(page.find("Change episodes", "button")));
    await switchNewEpisodes(page);
    assert.ok(page.find("Saving stops wanting new episodes", "p"));
    await switchNewEpisodes(page);
    assert.ok(page.find("No change", "p"));
  } finally {
    mock.timers.reset();
  }
});
