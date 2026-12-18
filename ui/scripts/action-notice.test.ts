// pnpm test
// #1881: Add, Save and Cancel Want each say they worked through the one Notice; a run reads Running until its result.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, Fragment, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, refusal, settle, words, type Answers, type Page } from "./page.ts";

after(done);

const { Notice } = await load<{ Notice: ComponentType }>("notice.tsx");
const { SettingsSubpage } = await load<{ SettingsSubpage: ComponentType<{ page: string; user: User; onChanged: () => void }> }>("pages/Settings.tsx");
const { SearchBar } = await load<{ SearchBar: ComponentType }>("search.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { Schedules } = await load<{ Schedules: ComponentType }>("pages/Schedules.tsx");
const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: unknown }> }>("fields.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");

/** The page with the app frame's Notice beside it, as `App` draws them. */
const withNotice = (page: () => ReturnType<typeof createElement>) => () => createElement(Fragment, null, page(), createElement(Notice));

const notice = (page: Page) => {
  const said = page.findAll((element) => element.classList.contains("action-notice"))[0];
  return said && { text: words(said), to: said.querySelector("a")?.getAttribute("href") ?? null };
};

const key = async (input: HTMLElement, name: string) => {
  await act(async () => input.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true })));
};

// ---- Save on a Settings page.

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const FIELDS = [
  field("metadata", "group", { fields: [field("metadata.films", "choice", { choices: ["tmdb", "relay"], default: "relay" }), field("metadata.shows", "choice", { choices: ["skyhook", "relay"], default: "relay" })] }),
  field("relay", "group", { fields: [field("relay.address", "text", { default: "https://relay.example.net" })] }),
];

const metadata = (refused: boolean): Answers => ({
  settings_get: { fields: FIELDS, values: { metadata: { films: "relay", shows: "relay" }, relay: { address: "https://relay.example.net" } }, origins: {}, restarting: false },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: [] },
  settings_save: {
    change: "1 setting",
    config: [],
    errors: refused ? [{ kind: null, id: null, field: "relay.address", message: "not an address" }] : [],
    restarting: false,
    secrets: [],
    settings: [],
  },
});

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const settings = (refused = false) =>
  mount(withNotice(() => createElement(SettingsSubpage, { page: "metadata", user: USER, onChanged: () => {} })), "/settings/metadata", metadata(refused));

// Mutation: `sayDone` never says: both fail.
test("Save on a Settings page says Saved, by its button and by Enter", async () => {
  const page = await settings();
  await page.type(page.find<HTMLInputElement>("relay.address", "input"), "https://relay.example.org");
  await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Save")[0]!);
  assert.deepEqual(notice(page), { text: "Saved", to: null });

  const again = await settings();
  await again.type(again.find<HTMLInputElement>("relay.address", "input"), "https://relay.example.org");
  await key(again.find("relay.address", "input"), "Enter");
  await settle();
  assert.deepEqual(notice(again), { text: "Saved", to: null });
});

// Mutation: the Draft's save answers true whatever was refused: the notice shows.
test("a refused save says nothing", async () => {
  const page = await settings(true);
  await page.type(page.find<HTMLInputElement>("relay.address", "input"), "xx");
  await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Save")[0]!);
  assert.match(page.text(), /Not an address/);
  assert.equal(notice(page), undefined);
});

// ---- Add, from search and from a Title's page.

const TITLE_ID = "title_quillmere00000000";
const IDS = { imdb_id: null, tmdb_id: 7, tvdb_id: null };
const TITLE = { id: TITLE_ID, ids: IDS, kind: "film", name: "Quillmere", needs_pick: false, never_upgrade: false, profile_id: "hd", removed: false, tags: [], year: 2019 };
const profile_list = { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {} };
const title_lookup = {
  known: null,
  media_path_choice: { matches: ["films"], media_path_id: "films", path: "/media/films", reason: "rule", rule: null },
  media_paths: [{ media_path_id: "films", read_only: false }],
  out: [true],
  out_dates: ["2019-03-01"],
  suggested_tags: [],
  tags: [],
  title: { kind: "film", name: "Quillmere", year: 2019, ids: IDS, parts: [{ season: null, number: null, running_minutes: 110 }] },
};
const want_add = (args: Record<string, unknown>) => ({ id: "want_1", matched: true, state: "missing", title: TITLE, ...args });
const dialog = () => document.querySelector<HTMLElement>("[role=dialog]");
const addInDialog = (page: Page) =>
  page.click([...(dialog()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((button) => words(button) === "Add") ?? assert.fail("the dialog's Add"));

// Mutation: the panel reopened after Add, as Cancel reopens it: the listbox check fails.
test("Add from search says Added with the Want's link, and ends the search", async () => {
  const found = { title: { ...title_lookup.title, facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] }, status: null }, known: null };
  const page = await mount(withNotice(() => createElement(SearchBar)), "/", {
    title_search: { titles: [found] },
    profile_list,
    title_lookup,
    want_add,
  });
  const search = page.find<HTMLInputElement>("Search films and shows", "input");
  await page.type(search, "quillmere");
  await page.click(page.findAll((element) => element.matches("[role=option] button"))[0] ?? assert.fail("its row"));
  await addInDialog(page);
  assert.equal(dialog(), null);
  assert.deepEqual(notice(page), { text: "Added Quillmere (2019)", to: "/wants/want_1" });
  assert.equal(document.querySelector("[role=listbox]"), null, "no results reopened under the notice");
  assert.equal(page.find<HTMLInputElement>("Search films and shows", "input").value, "");
});

const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2019-01-01",
  queued: false, release_dates: { cinema: null, digital: null, physical: null, air: null }, season: null,
  shadowed: false, state: "missing", title_id: TITLE_ID, running: "1h50m",
};
const titleGet = {
  ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
  seasons: [{ ...counts, bytes: 0, first_out_date: "2019-01-01", last_out_date: "2019-01-01", parts: [part], parts_total: 1, season: null }],
  title: { ...TITLE, removed: true }, unchecked: null, upgrades: [], upgrading: false, want: null,
};

// Mutation: the Title page's Add answers nothing to the dialog: the notice check fails.
test("Add on a Title's page says Added with the Want's link", async () => {
  const page = await mount(withNotice(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} })), `/titles/${TITLE_ID}`, {
    title_get: titleGet,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list,
    title_lookup,
    want_add,
  });
  await page.click(page.find("Add", "button"));
  await addInDialog(page);
  assert.deepEqual(notice(page), { text: "Added Quillmere (2019)", to: "/wants/want_1" });
});

// ---- Cancel Want.

const WANT_ID = "want_quillmere000000000";
const wantPage = (cancel: Answers[string]): Answers => ({
  want_get: {
    needs_help: [],
    seasons: [{ ...counts, parts: [part], season: null }],
    want: {
      added_at: "2026-12-14T09:00:00Z", choosing: [], id: WANT_ID, matched: true, missed: [], not_searched: null, picked: [],
      progress: { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0 },
      refusals: 0, scope: { selection: "all", specials: false, future: false }, state: "missing", title: TITLE,
    },
  },
  title_get: { ...titleGet, title: TITLE },
  warning_list: { items: [], total: 0, next_offset: null },
  want_cancel: cancel,
});

// Mutation: `CancelWantConfirm` says nothing: the first fails; it says whatever the answer: the second fails.
test("Cancel Want says Canceled with the Title's link, on the page it goes to", async () => {
  const page = await mount(withNotice(() => createElement(WantPage, { wantId: WANT_ID })), `/wants/${WANT_ID}`, wantPage({ id: WANT_ID }));
  await page.click(page.find("Cancel Want…", "button"));
  await page.click(page.find("Cancel Want", "button"));
  assert.equal(page.address(), "/wants");
  assert.deepEqual(notice(page), { text: "Canceled Quillmere (2019)", to: `/titles/${TITLE_ID}` });
});

test("a refused Cancel Want says nothing", async () => {
  const page = await mount(withNotice(() => createElement(WantPage, { wantId: WANT_ID })), `/wants/${WANT_ID}`, wantPage(() => refusal("conflict", "busy")));
  await page.click(page.find("Cancel Want…", "button"));
  await page.click(page.find("Cancel Want", "button"));
  assert.equal(notice(page), undefined);
});

// ---- Run now.

// Mutations: the row's word back to lowercase `running`; Running only while the call is out; Running kept past the next read; the button without its row in its name (#1890).
test("Run now reads Running on its row until the run's result shows", async () => {
  let run: "never" | "running" | "done" = "never";
  let readDone = () => {};
  const doneRead = new Promise<void>((read) => (readDone = read));
  const schedule = () => ({
    id: "schedule_scan",
    name: "library_scan",
    description: "Scans.",
    on: true,
    when: "6h",
    next_run_at: "2026-12-16T10:00:00Z",
    running_since: run === "running" ? "2026-12-16T09:00:00Z" : null,
    runs: run === "done" ? [{ started_at: "2026-12-16T09:00:00Z", failed: false, outcome: "no change" }] : [],
  });
  const page = await mount(() => createElement(DraftProvider, null, createElement(Schedules)), "/settings/schedules", {
    schedule_list: () => {
      if (run === "done") readDone();
      return { schedules: [schedule()] };
    },
    schedule_run: () => {
      run = "running";
      return {};
    },
  });
  const lastRun = () => words(page.findAll((element) => element.dataset.label === "Last run")[0] ?? assert.fail("its Last run"));
  assert.equal(lastRun(), "never");
  await page.click(page.find("Run library_scan now", "button"));
  assert.equal(lastRun(), "Running");
  run = "done";
  await act(async () => emit({ kind: "nudge", nudge: { name: "schedule" } }));
  await act(() => doneRead);
  await settle();
  assert.match(lastRun(), /no change$/);
});
