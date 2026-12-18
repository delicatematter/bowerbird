// pnpm test
// #2322: closing a panel gives focus back to the button that opened it, as `Modal` does for a dialog. Each panel
// is opened from the keyboard (its opener focused, then pressed) and closed by its own close button or Escape.
// Mutations: `useFocusBack`'s cleanup returning at once: every test fails on the body; its fallback by name dropped:
// the Warning and rule tests fail, their opener being drawn anew.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, PlacementRule } from "../src/types.ts";
import { done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { Warnings } = await load<{ Warnings: ComponentType }>("pages/Warnings.tsx");
const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
type RulesProps = { id: string; field: Field; rules: PlacementRule[]; tags: string[]; errors: string[]; onChange: (rules: PlacementRule[]) => void };
const { Rules } = await load<{ Rules: ComponentType<RulesProps> }>("pages/SettingsBlocks.tsx");

const TITLE_ID = "title_wrenfield00000000";
const WANT_ID = "want_wrenfield000000000";
const empty = { items: [], total: 0, next_offset: null };

const title = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: 9 }, kind: "show", name: "Wrenfield", needs_pick: false,
  never_upgrade: false, profile_id: "hd", removed: false, tags: ["show"], year: 2021,
};
const part = {
  absolute: null, choosing: false, id: "part_s1e1", name: null, number: 1, out: true, out_date: "2021-06-01", queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: "2021-06-01" }, season: 1, shadowed: false,
  state: "missing", title_id: TITLE_ID, running: "50m",
};
const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const season = { ...counts, bytes: 0, first_out_date: "2021-06-01", last_out_date: "2021-06-01", parts: [part], parts_total: 1, season: 1 };
const progress = { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, unreleased: 0, wants_better: 0 };
const want = { added_at: "2026-12-14T09:00:00Z", id: WANT_ID, matched: true, progress, scope: { selection: "all", specials: false, future: false }, state: "missing", title };
const detail = { ...want, best_seen: [], choosing: [], last_attempt: null, picked: [], not_searched: null, refusals: 0, missed: [] };

const answers: Answers = {
  "/auth/session": { oidc: null, setup: false, user: { added_at: "2026-01-01T00:00:00Z", display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true } },
  system_info: { hard_errors: [], mode: "live", started_at: "2026-01-01T00:00:00Z" },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  title_get: {
    ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
    seasons: [season], title, unchecked: null, upgrades: [], upgrading: false, want, want_state: "missing",
  },
  want_get: { needs_help: [], want: detail, seasons: [season] },
  want_rescope: { fulfilled: false, skipped: [], unskipped: [] },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, ...empty },
  release_list: { out: true, releases: [], running_release: null, terms: [], unsearched: [] },
  title_search: { titles: [] },
  tag_list: { tags: [{ tag: "show", origin: "classifier" }] },
  warning_list: empty,
  refusal_list: { refusals: [], seeding: [] },
  job_list: empty,
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  profile_list: { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {}, remove_refused: {} },
};

const button = (page: Page, name: string) => page.find<HTMLButtonElement>(name, "button");

/** Focuses the opener and presses it, as a keyboard does. */
async function open(page: Page, opener: HTMLElement) {
  opener.focus();
  await page.click(opener);
}

/** Opens with `opener`, closes with `close`, and names where focus went. */
async function walk(page: Page, opener: string, close: (page: Page) => Promise<void>) {
  await open(page, button(page, opener));
  await close(page);
  assert.equal(document.activeElement, button(page, opener), `focus back on ${opener}`);
}

const clickClose = (name: string) => async (page: Page) => {
  const close = button(page, name);
  // Focus is in the panel when its close button is pressed.
  close.focus();
  await page.click(close);
};
const escape = async (page: Page) => page.press(document.activeElement as HTMLElement, "Escape");

const onTitle = () => mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers);
const onWant = () => mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, answers);

test("Pick Release and Change match give focus back on a Title's page and its Want's page", async () => {
  for (const onPage of [onTitle, onWant]) {
    const page = await onPage();
    await walk(page, "Pick Release", clickClose("Close"));
    await walk(page, "Change match…", clickClose("Close"));
    await walk(page, "Change match…", escape);
  }
});

// #2617. Mutation: `useFocusBack` taking no `onClose` in `PickPanel` or `Rematch`: that panel stays open.
test("Escape closes Pick Release and Change match from wherever focus is, on a Title's page and its Want's page", async () => {
  for (const onPage of [onTitle, onWant]) {
    const page = await onPage();
    for (const name of ["Pick Release", "Change match…"]) {
      const opener = button(page, name);
      const panels = () => page.findAll((element) => element.matches("section.panel")).length;
      const before = panels();
      await open(page, opener);
      assert.equal(panels(), before + 1, `${name} opened`);
      opener.focus();
      await page.press(opener, "Escape");
      assert.equal(panels(), before, `${name} closed`);
    }
  }
});

test("Change episodes gives focus back on Cancel", async () => {
  const page = await onWant();
  await walk(page, "Change episodes", clickClose("Cancel"));
});

const TITLE = { ...title, id: "title_copper", name: "Copper Fields", year: 2019 };
const warning = (more: object) => ({
  answers: [], message: "", parts: [], paths: [], raised_at: "2026-01-01T00:00:00Z", reason: null, titles: [], want_id: null, title_want: null, ...more,
});
const warnings = (items: object[]): Answers => ({
  ...answers,
  warning_list: (args: Record<string, unknown>) => (args.dismissed ? empty : { items, total: items.length, next_offset: null }),
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  config_list: { kinds: [{ kind: "tracker", folder: "config/trackers", items: [] }] },
});

// Each opens in place of the Warning's answers, so the button focus goes back to is drawn anew.
test("a Warning's Pick Release and its Profile pick give focus back to the answer drawn again", async () => {
  const incomplete = warning({
    id: "warning_short", kind: "file_incomplete", title: TITLE, parts: [{ id: "part_s1e2", season: 1, number: 2 }],
    title_want: { id: "want_1", state: "searching" },
  });
  const gone = warning({ id: "warning_gone", kind: "file_gone", answers: ["want"], title: { ...TITLE, profile_id: null } });
  const page = await mount(Warnings, "/settings/warnings", warnings([incomplete, gone]));
  await walk(page, "Pick Release", clickClose("Close"));
  const wantAgain = words(page.findAll((element) => element.tagName === "BUTTON" && element.closest(".warning-answers") !== null).at(-1)!);
  await walk(page, wantAgain, clickClose("Back"));
});

const metadata = (name: string, year: number, tmdb_id: number) => ({
  facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] },
  ids: { imdb_id: null, tmdb_id, tvdb_id: null }, kind: "film", name, parts: [], status: null, year,
});
const attempt = {
  attempted_at: "2026-12-14T09:00:00Z", attempts: 1, candidates: [metadata("Lantern Bay", 1931, 101)],
  file: { media_path_id: "movies", path: "Lantern Bay (1931)/Lantern Bay.mkv" }, kind: "film", name: "Lantern Bay", not_found: false,
  reason: "", title_id: "title_pick", want_id: null, year: 1931,
};
const file = { media_path_id: "movies", path: "home video 03.mkv", reason: "no_year" };

test("the Unmatched tab's Search for another… and Say what it is… give focus back on Close", async () => {
  const page = await mount(Library, "/?unmatched", {
    ...answers,
    library_unmatched: { ignored: {}, items: [file], media_paths: { movies: 1 }, next_offset: null, reasons: { no_year: 1 }, total: 1, waiting: 1 },
    match_attempt_list: (args: Record<string, unknown>) => {
      const items = args.needs_pick ? [attempt] : [];
      return { adopted_needs_pick: 0, adopted_waiting: 0, items, library_matched: 0, next_offset: null, total: items.length };
    },
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
    title_list: { all: 0, items: [], media_paths: [], total: 0, next_offset: null },
  });
  await walk(page, "Search for another…", clickClose("Close"));
  await walk(page, "Say what it is…", clickClose("Close"));
});

const placement = { key: "placement", shape: "list", nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text" } as unknown as Field;

// The form is drawn in place of + Rule.
test("a placement rule's form gives focus back to + Rule on Cancel rule and on Escape", async () => {
  const page = await mount(() => createElement(Rules, { id: "films", field: placement, rules: [], tags: [], errors: [], onChange: () => {} }), "/", {});
  await walk(page, "+ Rule", clickClose("Cancel rule"));
  await walk(page, "+ Rule", escape);
});
