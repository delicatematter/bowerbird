// pnpm test
// #1909: removing a Title says so, leaves the Library's totals, and its page and search row
// ask for it again.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import { calls, done, load, mount, settle, words, type Answers, type Page } from "./page.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { SearchBar } = await load<{ SearchBar: ComponentType }>("search.tsx");
const { navigate } = await load<{ navigate: (to: string) => void }>("router.tsx");
const { Candidates } = await load<{ Candidates: ComponentType<Record<string, unknown>> }>("pick.tsx");

const TITLE_ID = "title_quillmere00000000";
const GB = 1_000_000_000;
const IDS = { imdb_id: null, tmdb_id: 7, tvdb_id: null };
const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2019-01-01",
  queued: false, release_dates: { cinema: null, digital: null, physical: null, air: null }, season: null,
  shadowed: false, state: "available", title_id: TITLE_ID, running: "1h50m",
};
const FILE = {
  added_at: "2026-01-01T00:00:00Z", bytes: 4 * GB, id: "media_file_1", media_path_id: "films", not_found: false,
  part_id: "part_film", path: "Quillmere (2019)/Quillmere (2019).mkv", piece: null, level: null, unchecked: null, unmet: null,
  wants_better: false, quality: { resolution: "1080p", source: "bluray" }, revision: { version: 1, repack: false },
};
const titleGet = (removed: boolean) => ({
  ...counts, bytes: 4 * GB, downloads: [], file_gone: [], held: !removed, jobs: [], media_files: removed ? [] : [FILE], not_found: 0, resolution: null,
  seasons: [{ ...counts, bytes: 4 * GB, first_out_date: "2019-01-01", last_out_date: "2019-01-01", parts: [part], parts_total: 1, season: null }],
  title: { id: TITLE_ID, ids: IDS, kind: "film", name: "Quillmere", needs_pick: false, never_upgrade: false, profile_id: "hd", removed, tags: [], year: 2019 },
  unchecked: null, upgrades: [], upgrading: false, want: null,
});
const mediaPaths = (files: number) => ({
  held: { bytes: files * GB, files, titles: 17 },
  media_paths: [{ effective_methods: [], held: { bytes: files * GB, files, titles: 17 }, last_scan: null, media_path_id: "films", path: "/media/films", placement: [], storage: {} }],
  tags: [],
});
const profile_list = { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {} };
const REMOVED_KNOWN = { gone: false, held: false, removed: true, title_id: TITLE_ID, want_id: null, want_state: null };
const title_lookup = {
  known: REMOVED_KNOWN,
  media_path_choice: { matches: ["films"], media_path_id: "films", path: "/media/films", reason: "rule", rule: null },
  media_paths: [{ media_path_id: "films", read_only: false }],
  out: [true],
  out_dates: ["2019-03-01"],
  suggested_tags: [],
  tags: [],
  title: { kind: "film", name: "Quillmere", year: 2019, ids: IDS, parts: [{ season: null, number: null, running_minutes: 110 }] },
};
const empty = { items: [], total: 0, next_offset: null };

/** The Library and a Title's page over one store, where `title_remove` takes it out. */
function library(): Answers {
  let removed = false;
  return {
    "/auth/session": {
      oidc: null,
      setup: false,
      user: { added_at: "2026-01-01T00:00:00Z", display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
    },
    system_info: { hard_errors: [], mode: "live", started_at: "2026-01-01T00:00:00Z" },
    onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
    warning_list: empty,
    library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, ...empty },
    title_list: { all: 17, items: [], media_paths: [{ media_path_id: "films", titles: 17 }], total: 17, next_offset: null },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list,
    title_get: () => titleGet(removed),
    media_path_list: () => mediaPaths(removed ? 46 : 47),
    title_remove: (args: Record<string, unknown>) => {
      if (!args.plan) removed = true;
      return { title: titleGet(removed).title, files: 1, deletes_files: false, kept: [], not_on_disk: 0 };
    },
  };
}

const dialog = () => document.querySelector<HTMLElement>("[role=dialog]")!;
const head = (page: Page) => page.findAll((element) => element.className === "library-scan-state")[0]?.textContent ?? "";
const notice = (page: Page) => page.findAll((element) => element.classList.contains("action-notice"))[0];

test("removing a Title says Removed with its name, and the Library's count drops by its files", async () => {
  const page = await mount(App, "/", library());
  assert.match(head(page), /^47 files · 47GB/);
  await act(async () => navigate(`/titles/${TITLE_ID}`));
  await settle();
  await page.click(page.find("Remove…", "button"));
  await page.click(page.find("Remove", "button"));
  assert.equal(page.address(), "/");
  const said = notice(page);
  assert.equal(said && words(said), "Removed Quillmere (2019)");
  assert.equal(said?.querySelector("a")?.getAttribute("href"), `/titles/${TITLE_ID}`);
  assert.match(head(page), /^46 files · 46GB/);
});

test("a removed Title's page asks for it again with Add, then shows it held", async () => {
  let removed = true;
  const open = () => mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers);
  const answers: Answers = {
    title_get: () => titleGet(removed),
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list,
    title_lookup,
    want_add: (args: Record<string, unknown>) => {
      removed = false;
      return { id: "want_1", matched: true, state: "available", title: titleGet(false).title, ...args };
    },
  };
  const page = await open();
  assert.match(page.text(), /^Quillmere · Removed/);
  assert.equal(page.findAll((element) => words(element) === "Search").length, 0, "no way back but a search");
  await page.click(page.find("Add", "button"));
  const submit = [...dialog().querySelectorAll<HTMLButtonElement>("button")].find((button) => words(button) === "Add");
  await page.click(submit ?? assert.fail("the add dialog's Add"));
  const asked = calls.filter((call) => call.name === "want_add").map((call) => call.args);
  assert.deepEqual(
    asked.map(({ kind, name, ids }) => ({ kind, name, ids })),
    [{ kind: "film", name: "Quillmere", ids: IDS }],
  );
  assert.equal(dialog(), null, "the dialog closes once asked");
  const again = await open();
  assert.doesNotMatch(again.text(), /Removed/);
  assert.match(again.text(), /Quillmere \(2019\)\.mkv/, "the page reads the Title again");
});

test("a removed Title reads Removed in search, and choosing it opens Add", async () => {
  const removedRow = {
    title: { ...title_lookup.title, facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] }, status: null },
    known: REMOVED_KNOWN,
  };
  const page = await mount(SearchBar, "/", {
    title_search: (args: Record<string, unknown>) => ({ titles: args.local ? [removedRow] : [] }),
    profile_list,
    title_lookup,
  });
  await page.type(page.find<HTMLInputElement>("Search films and shows", "input"), "quillmere");
  const pills = page.findAll((element) => element.matches("[role=option] .pill, [role=option] .search-add")).map(words);
  assert.deepEqual(pills, ["Removed", "Add"]);
  await page.click(page.findAll((element) => element.matches("[role=option] button"))[0] ?? assert.fail("its row"));
  assert.ok(dialog(), "the add dialog, as for a Title never asked");
  assert.equal(calls.filter((call) => call.name === "title_lookup").length, 1);
});

// Mutation: Candidates reads a removed Title's `known` as held: "Already in the library".
test("a removed Title among a match's candidates reads Removed, not Already in the library", async () => {
  const found = [{ title: title_lookup.title, known: REMOVED_KNOWN }];
  const page = await mount(() => createElement(Candidates, { found, onPick: () => {}, ownTitleId: "title_other" }), "/", {});
  const label = page.findAll((element) => element.matches(".known a"))[0];
  assert.equal(label && words(label), "Removed");
  assert.equal(label?.getAttribute("href"), `/titles/${TITLE_ID}`);
});

// #1870, #1890: the confirm opens on Keep and words the files as a Warning's Remove does; Change match opens on its name
// field. Mutations: `Confirm` focusing its action: the first focus check fails; `Rematch` without its focus effect: the
// name field check fails; Escape not wired to Back: the opener check fails.
test("Remove opens on Keep and Escape gives focus back; Change match opens on its name field", async () => {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, library());
  const remove = page.find("Remove…", "button");
  remove.focus();
  await page.click(remove);
  assert.equal(document.activeElement?.textContent, "Keep");
  assert.match(page.text(), /Remove Quillmere \(2019\)\? 1 file stays on disk, out of the Library\. Remove Keep/);
  await page.press(document.activeElement as HTMLElement, "Escape");
  assert.equal(document.activeElement, page.find("Remove…", "button"));

  const change = page.find("Change match…", "button");
  change.focus();
  await page.click(change);
  assert.equal(document.activeElement?.getAttribute("aria-label"), "Name");
  await page.press(document.activeElement as HTMLElement, "Escape");
  assert.equal(document.activeElement, page.find("Change match…", "button"));
});
