// pnpm test
// #1888: a show's season rows: the switch says Wanted, a folded row counts its specials, the strip
// numbers a short season only, and an episode's buttons keep their columns.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, words } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_saltmarsh00000000";

const part = (season: number, number: number, state: string, out = true) => ({
  absolute: null,
  choosing: false,
  id: `part_s${season}e${number}`,
  // Season 2's names run long, one all in capitals as some sources give them.
  name: season !== 2 ? `Chapter ${number}` : number === 3 ? "THE LONG WALK HOME (PART ONE)" : `Chapter ${number}, where the tide comes in over the salt flats`,
  number,
  out,
  out_date: out ? "2021-03-02" : "2027-03-02",
  queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: out ? "2021-03-01" : "2027-03-01" },
  season,
  shadowed: false,
  state,
  title_id: TITLE_ID,
});

const counts = { parts_missing: 0, parts_needs_help: 0, parts_processing: 0, parts_unreleased: 0 };

const season = (number: number, more: object) => ({
  ...counts,
  bytes: 0,
  first_out_date: "2021-03-02",
  last_out_date: "2021-03-02",
  parts_available: 0,
  parts_out: 0,
  parts_out_all: 0,
  parts_total: 0,
 
  season: number,
  ...more,
});

// Season 2: 20 episodes. Season 1: 10, the last not out and not wanted. Season 3 and the specials are
// served without Parts: they fold.
const seasonTwo = Array.from({ length: 20 }, (_, at) => part(2, at + 1, at < 4 ? "available" : "missing"));
const seasonOne = Array.from({ length: 10 }, (_, at) => part(1, at + 1, at < 9 ? "available" : "skipped", at < 9));

const title_get = {
  ...counts,
  bytes: 0,
  downloads: [],
  file_gone: [],
  held: true,
  jobs: [],
  media_files: [],
  not_found: 0,
  parts_available: 13,
  parts_out: 29,
  parts_out_all: 39,
  resolution: null,
  seasons: [
    season(0, { parts_total: 21 }),
    season(1, { parts: seasonOne, parts_available: 9, parts_out: 9, parts_out_all: 9, parts_total: 10 }),
    season(2, { parts: seasonTwo, parts_available: 4, parts_out: 20, parts_out_all: 20, parts_total: 20 }),
    season(3, { parts_out_all: 10, parts_total: 10 }),
  ],
  title: {
    id: TITLE_ID,
    ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null },
    kind: "show",
    name: "Saltmarsh Lane",
    needs_pick: false,
    never_upgrade: false,
    profile_id: null,
    removed: false,
    tags: [],
    year: 2019,
  },
  unchecked: null,
  upgrades: [],
  upgrading: false,
  want: null,
};

const page = () =>
  mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { new_want_profile_id: "any", new_want_users: {}, profiles: [], titles: {} },
  });

const head = (shown: Awaited<ReturnType<typeof page>>, name: string) => {
  const summary = shown.find(name, "h2").parentElement;
  assert.ok(summary);
  return summary;
};

// Mutation: the label's <span>Wanted</span> dropped: the switch is found by its aria-label only.
test("a season's switch carries the visible word Wanted", async () => {
  const shown = await page();
  const toggle = shown.find("Season 2 wanted", "button");
  const label = toggle.closest("label");
  assert.ok(label, "the switch sits in a label");
  assert.equal(words(label), "Not wanted", "an off switch reads the state the rows read");
});

// Mutation: Folded without its specials term reads "1 season · 10 episodes".
test("a folded group counts its specials apart from its episodes", async () => {
  const shown = await page();
  assert.equal(words(head(shown, "Season 3, Specials").querySelector(".count") ?? document.body), "1 season · 10 episodes · 21 specials");
});

// Mutation: seasonWords' aired-of-total form back: Season 1 reads "9 in library · 9 of 10 out".
test("each season head reads held of out, as the show's head does", async () => {
  const shown = await page();
  assert.equal(words(head(shown, "Season 2").querySelector(".count") ?? document.body), "4 of 20 episodes in Library");
  assert.equal(words(head(shown, "Season 1").querySelector(".count") ?? document.body), "9 of 9 episodes in Library");
});

// Mutation: labels given past LABELED_FRAMES: Season 2's frames read 1 to 20.
test("a short season's strip numbers its episodes, a long one's shows the frames alone", async () => {
  const shown = await page();
  const numbers = (name: string) => [...head(shown, name).querySelectorAll(".strip .frames i")].map((frame) => words(frame));
  assert.deepEqual(numbers("Season 1"), ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]);
  assert.deepEqual(numbers("Season 2"), Array(20).fill(""));
});

// Mutation: Want and Pick Release back in one cell: the not-out row's Want moves into Pick Release's column.
test("an episode's Want and Pick Release keep their own columns", async () => {
  const shown = await page();
  const row = (code: string) => shown.find(code, "td").parentElement as HTMLTableRowElement;
  const at = (tr: HTMLTableRowElement, name: string) =>
    [...tr.cells].findIndex((cell) => [...cell.querySelectorAll("button")].some((button) => words(button) === name));
  assert.equal(at(row("S01E10"), "Want…"), at(row("S01E09"), "Pick Release") - 1);
  assert.equal(at(row("S01E10"), "Pick Release"), -1, "not out: nothing to pick");
  assert.ok(at(row("S01E09"), "Pick Release") < [...row("S01E09").cells].findIndex((cell) => cell.className === "value"));
});

// #2006: each table sized its columns to its own names. jsdom does no layout; narrow.mjs measures the x in Chrome.
// Mutations: `ColumnTable` back to a plain <table>; Season 2 given its own widths; the fixed layout rule dropped.
test("both seasons share one column set, Pick Release in the same column", async () => {
  const shown = await page();
  const row = (code: string) => shown.find(code, "td").parentElement as HTMLTableRowElement;
  const pick = (code: string) => [...row(code).cells].findIndex((cell) => words(cell) === "Pick Release");
  const [one, two] = ["S01E01", "S02E01"].map((code) => row(code).closest("table") as HTMLTableElement);
  const widths = (table: HTMLTableElement) => [...table.querySelectorAll("col")].map((col) => col.style.width);
  assert.notEqual(one, two);
  assert.ok(widths(one).length > 0);
  assert.deepEqual(widths(one), widths(two));
  assert.equal(pick("S01E01"), pick("S02E01"));
  for (const each of [...one.rows, ...two.rows]) assert.equal(each.cells.length, one.querySelectorAll("col").length, "a cell per column");
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  assert.match(css, /table\.columns\s*\{[^}]*table-layout:\s*fixed/);
});

// Mutations: the name's `title` dropped; `episodeName` not called.
test("a cut episode name carries its full text, and one in capitals reads like its neighbors", async () => {
  const shown = await page();
  const name = (code: string) => (shown.find(code, "td").parentElement as HTMLTableRowElement).querySelector(".name span") as HTMLElement;
  assert.equal(name("S02E01").title, "Chapter 1, where the tide comes in over the salt flats");
  assert.equal(words(name("S02E03")), "The Long Walk Home (Part One)");
  assert.equal(name("S02E03").title, "The Long Walk Home (Part One)");
});

// #1921. Mutations: `onWant` asking for the season whole (want_add names season 2); `onWantOf`
// always giving the switch (Season 1 wanted is found).
test("on a held show with no Want, a season's switch asks for its unheld episodes only", async () => {
  const held = { ...title_get, seasons: title_get.seasons.map((s) => (s.season === 1 ? { ...s, parts: seasonOne.slice(0, 9) } : s)) };
  const shown = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: held,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { new_want_profile_id: "any", new_want_users: {}, profiles: [], titles: {} },
    title_lookup: { known: null, media_path_choice: null, media_paths: [], out: [], out_dates: [], suggested_tags: [], tags: ["show"], title: { ...held.title, parts: [] } },
    release_list: { out: true, unsearched: [], releases: [] },
    want_add: { id: "want_1", matched: true, state: "wanted" },
  });
  assert.equal(shown.findAll((element) => element.getAttribute("aria-label") === "Season 1 wanted").length, 0, "all held: no switch");
  await shown.click(shown.find("Season 2 wanted", "button"));
  // The dialog draws outside the page's root.
  const dialog = document.querySelector("[role=dialog]");
  const add = [...(dialog?.querySelectorAll("button") ?? [])].find((button) => words(button) === "Add");
  assert.ok(add, "the Add dialog opens");
  await shown.click(add);
  const asked = calls.find((call) => call.name === "want_add");
  assert.ok(asked, words(dialog ?? document.body));
  assert.deepEqual(asked.args.scope, {
    future: false,
    selection: { seasons: [], parts: seasonTwo.slice(4).map(({ season, number }) => ({ season, number })) },
  });
});

// #1890: a screen reader lists buttons by name, so a row's button says its row. Mutation: the episode Want's aria-label
// dropped: the repeated Want fails the check.
test("no two buttons on a show's page share a name, and an episode's Want names its episode", async () => {
  const shown = await page();
  const names = shown.findAll((element) => element.tagName === "BUTTON").map((button) => button.getAttribute("aria-label") ?? words(button));
  assert.deepEqual(names.filter((name, at) => names.indexOf(name) !== at), []);
  assert.ok(names.includes("Want… S01E10"), "its name holds its visible word");
  assert.ok(names.includes("Pick Release S02E01"));
});

// #2004: one word per control. Mutations: `wantAsks` not passed (the episode reads Want with no Want open); `wantLabel`
// ignoring `asks` (Want… while the show's Want adds it at once); the switch's word back to Want.
test("an episode's Want ends in … only where it opens the add dialog, and no season switch shares its word", async () => {
  type Shown = Awaited<ReturnType<typeof page>>;
  const visible = (shown: Shown, code: string, asks = true) => words(shown.find(`${asks ? "Want…" : "Want"} ${code}`, "button"));
  const switches = (shown: Shown) => shown.findAll((element) => element.classList.contains("season-want")).map((element) => words(element));

  const asking = await page();
  assert.equal(visible(asking, "S01E10"), "Want…");
  assert.ok(switches(asking).length > 0);
  assert.deepEqual([...new Set(switches(asking))].sort(), ["In Library", "Not wanted"], "off reads Not wanted, or In Library with every episode held (#2751)");

  const want = { id: "want_1", matched: true, state: "missing", scope: { selection: { seasons: [2], parts: [], seasonless: false }, future: false, specials: false } };
  const open = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: { ...title_get, want },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { new_want_profile_id: "any", new_want_users: {}, profiles: [], titles: {} },
  });
  assert.equal(visible(open, "S01E10", false), "Want");
  assert.deepEqual([...new Set(switches(open))].sort(), ["In Library", "Not wanted", "Wanted"]);
});
