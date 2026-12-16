// node --test scripts/
// #1950: want_rescope refuses a Scope that asks for nothing. The Want page's editor reads Nothing
// with Save off, and a show page's last ask switched off cancels the Want after its confirm.
import assert from "node:assert/strict";
import { after, mock, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, settle, until } from "./page.ts";

after(done);

/** Runs `step` with the clock stopped: only timers already due fire (#2057). */
async function stopped(step: Promise<void>) {
  let finished = false;
  const run = step.finally(() => (finished = true));
  const tick = async () => {
    mock.timers.tick(0);
    await new Promise((resolve) => setImmediate(resolve));
  };
  await until("the step to finish", () => finished, tick);
  await run;
}

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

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
      parts_total_out: 2,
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

const sent = (name: string) => calls.filter((call) => call.name === name).map((call) => call.args);

// Mutation: `none` false in ScopeEditor: the preview reads nothing and Save waits on a plan the server refuses.
test("Change episodes cleared to nothing reads Nothing and keeps Save off", async () => {
  const page = await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, {
    want_get: { needs_help: [], seasons: title_get(seasonOne).seasons, want: want({ selection: seasonOne, specials: false, future: true }) },
    title_get: title_get(seasonOne),
    warning_list: { items: [], total: 0, next_offset: null },
    want_rescope: { applied: false, change: null, fulfilled: false, skipped: [], unskipped: [], want: want({}) },
  });
  // The editor plans after a pause: on a loaded machine the clicks outlast it, and season 1's plan went out.
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    await stopped(page.click(page.find("Change episodes", "button")));
    await stopped(page.click(page.find("Clear", "button")));
    await stopped(page.click(page.find("New episodes", "button")));
    mock.timers.tick(200);
    await stopped(settle());
  } finally {
    mock.timers.reset();
  }
  assert.ok(page.find("Nothing", "p"));
  assert.equal(page.find<HTMLButtonElement>("Save", "button").disabled, true);
  assert.deepEqual(sent("want_rescope"), [], "nothing asked of the server");
});

// Mutation: NewEpisodes rescoping without `scopeIsEmpty`: want_rescope is sent the empty Scope.
test("New episodes off when it is all the Want asks cancels the Want after the confirm", async () => {
  const future = { selection: { seasons: [], parts: [] }, specials: false, future: true };
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: title_get(future),
    tracker_list: { scripts: [], trackers: [] },
    profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [], titles: {} },
    want_cancel: want({ selection: { seasons: [], parts: [] }, specials: false, future: false }),
  });
  await page.click(page.find("Get new episodes", "button"));
  assert.deepEqual(sent("want_cancel"), [], "nothing before the confirm");
  await page.click(page.find("Cancel want", "button"));
  assert.deepEqual(sent("want_cancel"), [{ want_id: WANT_ID }]);
  assert.deepEqual(sent("want_rescope"), []);
});
