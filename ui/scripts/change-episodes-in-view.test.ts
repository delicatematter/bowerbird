// pnpm test
// #2431: Change episodes opened its editor under every other panel, out of view, and the button seemed to do nothing.
import assert from "node:assert/strict";
import { after, mock, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, settle, stopped, type Answers } from "./page.ts";

after(done);

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");

const TITLE_ID = "title_marrowdale0000000";
const WANT_ID = "want_marrowdale00000000";

const title = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: 9 }, kind: "show", name: "Marrowdale", needs_pick: false,
  never_upgrade: false, profile_id: "hd", removed: false, tags: [], year: 2021,
};
const part = (number: number, state: string) => ({
  absolute: null, choosing: false, id: `part_s1e${number}`, name: null, number, out: true, out_date: "2021-06-01", queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: "2021-06-01" }, season: 1, shadowed: false,
  state, title_id: TITLE_ID, running: "50m",
});
const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 2, parts_out_all: 2, parts_processing: 0, parts_unreleased: 0 };
const season = { ...counts, bytes: 0, first_out_date: "2021-06-01", last_out_date: "2021-06-01", parts: [part(1, "downloading"), part(2, "missing")], parts_total: 2, season: 1 };
const progress = { available: 0, choosing: 0, downloading: 1, missing: 1, needs_help: 0, parts: 2, processing: 0, queued: 0, searching: 0, unreleased: 0, wants_better: 0 };
const want = { added_at: "2026-12-14T09:00:00Z", id: WANT_ID, matched: true, progress, scope: { selection: "all", specials: false, future: false }, state: "downloading", title };
const detail = { ...want, best_seen: [], choosing: [], last_attempt: null, picked: [], not_searched: null, refusals: 0, missed: [] };
const download = {
  bytes: 2_000_000_000, bytes_done: 600_000_000, bytes_downloaded: null, bytes_per_second: 2_000_000, bytes_uploaded: null,
  client_download_id: "download1", leechers: null, message: null, part_ids: ["part_s1e1"], progress: 0.3, ratio: null,
  reported_at: "2026-12-14T10:00:00Z", reported_state: null, seconds_left: 700, seeders: null, state: "downloading", stopping: false,
  stuck: null, upload_bytes_per_second: null,
};

const answers: Answers = {
  title_get: {
    ...counts, bytes: 0, downloads: [download], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
    seasons: [season], title, unchecked: null, upgrades: [], upgrading: false, want, want_state: "downloading",
  },
  want_get: { needs_help: [], want: detail, seasons: [season] },
  want_rescope: { applied: false, change: null, fulfilled: false, skipped: [], unskipped: [], want },
  warning_list: { items: [], total: 0, next_offset: null },
  refusal_list: { refusals: [], seeding: [] },
  profile_list: { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {}, remove_refused: {} },
};

const scrolled: Element[] = [];
Element.prototype.scrollIntoView = function (this: Element) {
  scrolled.push(this);
};

// Mutations: the editor drawn after Downloads again: the order check fails; no focus effect: focus stays on the
// button; no scroll once the plan is in: the second scroll is missing.
test("Change episodes opens its editor above Downloads, in view, with focus in it", async () => {
  const page = await mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, answers);
  const opener = page.find("Change episodes", "button");
  opener.focus();
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    await stopped(page.click(opener));
    const editor = page.find("Episodes", "h2").closest("section");
    assert.ok(editor);
    const downloads = page.find("Downloads", "h2").closest("section");
    assert.ok(downloads && editor.compareDocumentPosition(downloads) & Node.DOCUMENT_POSITION_FOLLOWING, "above Downloads");
    assert.deepEqual(scrolled, [editor], "brought into view as it opens");
    assert.ok(editor.contains(document.activeElement), "focus moves into it");
    // Its plan's preview makes it taller, so it is brought into view again, once.
    mock.timers.tick(200);
    await stopped(settle());
  } finally {
    mock.timers.reset();
  }
  assert.ok(page.find("No change", "p"), "the plan is in");
  assert.equal(scrolled.length, 2);
});
