// pnpm test
// #2759, #2769: the Organizer's Watched column, its Never watched filter and its sort exist only while a Jellyfin or a
// Plex syncs watch data.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

const counts = { parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };

function row(id: string, name: string, kind: string, watched: { at: string | null; parts: number } | null, available = 1) {
  return {
    ...counts,
    parts_available: available,
    title: { id, ids: { imdb_id: null, tmdb_id: null, tvdb_id: null }, kind, name, genre: null, needs_pick: false, locked: false, profile_id: "hd", removed: false, tags: [], year: 2001, rating: null },
    bytes: 1, downloads: [], held: true, not_found: 0, resolution: "1080p", unchecked: null, upgrading: false, want_state: "available",
    media_path_id: "films", added_at: "2026-01-01T00:00:00Z", hdr: "sdr", per_hour: null, target: null, watched, findings: [],
  };
}

const ROWS = [
  row("title_amber", "Amber Coast", "film", { at: "2026-12-01T12:00:00Z", parts: 1 }),
  row("title_birch", "Birch Lane", "film", { at: null, parts: 1 }),
  row("title_cedar", "Cedar Hall", "show", { at: "2026-12-10T12:00:00Z", parts: 2 }, 3),
  row("title_dusk", "Dusk Ward", "film", null),
];

const jellyfin = (sync: boolean) => ({
  kinds: [{ folder: "jellyfin_sinks", kind: "jellyfin_sink", items: [{ errors: [], id: "home", item: { url: "http://jellyfin:8096", api_key: "k", sync_watch_data: sync } }] }],
});

const plex = { kinds: [{ folder: "plex_servers", kind: "plex_server", items: [{ errors: [], id: "den", item: { url: "http://plex:32400", token: "t", sync_watch_data: true } }] }] };

/** `sync`: the Jellyfin syncs; `plexSyncs`: a Plex that syncs is there too. */
function answers(sync: boolean, plexSyncs = false): Answers {
  return {
    title_list: { items: ROWS, total: ROWS.length, next_offset: null, all: ROWS.length, media_paths: [] },
    config_list: (args: Record<string, unknown>) =>
      args.kind === "jellyfin_sink" ? jellyfin(sync) : args.kind === "plex_server" && plexSyncs ? plex : { kinds: [] },
    profile_list: { new_want_profile_id: "hd", remove_refused: {}, titles: {}, profiles: [{ id: "hd", tolerance: "10%", levels: [], item: { levels: [] }, choose_after: "1h", description: null, origin: "builtin" }] },
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, tags: [], media_paths: [] },
    task_list: { items: [], total: 0, next_offset: null, queued: 0, running: null, done: 0, failed: 0, canceled: 0, titles: [] },
    onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
    library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
    warning_list: { items: [], total: 0, next_offset: null },
  };
}

const heads = (page: Page) => words(page.findAll((element) => element.matches(".organizer-head"))[0]);
const watchedOf = (page: Page, name: string) => {
  const title = page.findAll((element) => element.matches(".organizer-title") && words(element).startsWith(name))[0];
  const cells = [...(title.closest("[data-row]") as HTMLElement).children] as HTMLElement[];
  const at = page.findAll((element) => element.parentElement?.matches(".organizer-head") === true).findIndex((head) => words(head) === "Watched");
  return words(cells[at]);
};
/** The Never watched filters, the Filters row opened first. */
async function toggles(page: Page) {
  const filters = page.find<HTMLButtonElement>("Filters", "BUTTON");
  if (filters.getAttribute("aria-expanded") === "false") await page.click(filters);
  return page.findAll((element) => element.tagName === "LABEL" && words(element) === "Never watched").map((label) => label.querySelector("input") as HTMLInputElement);
}
const sorts = (page: Page) => [...(page.find("Sort", "SELECT") as HTMLSelectElement).options].map((option) => option.textContent);

// Mutation: `columnsOf` adding Watched whatever `watching` says: the head shows without a syncing Jellyfin.
test("with a Jellyfin syncing, Organize shows the Watched column, its filter and its sort", async () => {
  const page = await mount(Library, "/?organize", answers(true));
  assert.match(heads(page), /Watched/);
  assert.equal(watchedOf(page, "Amber Coast"), "1 Dec 2026");
  assert.equal(watchedOf(page, "Birch Lane"), "Watched");
  assert.equal(watchedOf(page, "Cedar Hall"), "10 Dec 2026 · 2/3");
  assert.equal(watchedOf(page, "Dusk Ward"), "");
  assert.ok(sorts(page).includes("Last watched"));
  await page.click((await toggles(page))[0]);
  assert.equal(page.address(), "/?unwatched&organize");
  assert.equal(page.findAll((element) => element.matches(".organizer-title")).length, 1, "Dusk Ward alone");
});

// Mutation: `libraryView` filtering `unwatched` without `watching`: only Dusk Ward is left.
test("with no Jellyfin syncing, the column, the filter and the sort do not exist", async () => {
  const page = await mount(Library, "/?organize&unwatched&sort=watched", answers(false));
  assert.doesNotMatch(heads(page), /Watched/);
  assert.equal((await toggles(page)).length, 0);
  assert.ok(!sorts(page).includes("Last watched"));
  assert.equal(page.findAll((element) => element.matches(".organizer-title")).length, 4, "the address's filter applies nothing");
});

test("the cards have no watch filter, a Jellyfin syncing or not", async () => {
  const page = await mount(Library, "/", answers(true));
  assert.equal((await toggles(page)).length, 0);
  assert.ok(!sorts(page).includes("Last watched"));
});

// Mutation: `useWatchSync` reading only `jellyfin_sink`: the head shows no Watched with a Plex alone syncing.
test("with a Plex syncing and no Jellyfin, Organize shows the Watched column", async () => {
  const page = await mount(Library, "/?organize", answers(false, true));
  assert.match(heads(page), /Watched/);
  assert.equal(watchedOf(page, "Amber Coast"), "1 Dec 2026");
  assert.ok(sorts(page).includes("Last watched"));
});
