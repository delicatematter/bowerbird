// node --test scripts/
// #1434: the Library's Unmatched tab as design #967 draws it: its sections, filters and actions.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { all, calls, done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

type File = { media_path_id: string; path: string; reason: string };

const FILES: File[] = [
  { media_path_id: "movies", path: "home video 03.mkv", reason: "no_year" },
  { media_path_id: "standup", path: "DVD_RIP/VIDEO_TS", reason: "disc_folder" },
  { media_path_id: "movies", path: "Quiet Orchard/sample.mkv", reason: "extra_video" },
];

const metadata = (name: string, year: number, tmdb_id: number) => ({
  facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] },
  ids: { imdb_id: null, tmdb_id, tvdb_id: null },
  kind: "film",
  name,
  parts: [],
  status: null,
  year,
});

const attempt = (title_id: string, name: string, year: number, path: string, not_found: boolean, candidates: unknown[]) => ({
  attempted_at: "2026-12-14T09:00:00Z",
  attempts: 1,
  candidates,
  file: { media_path_id: "movies", path },
  kind: "film",
  name,
  not_found,
  reason: "",
  title_id,
  want_id: null,
  year,
});

const PICK = attempt("title_pick", "Lantern Bay", 1931, "Lantern Bay (1931)/Lantern Bay.mkv", false, [
  metadata("Lantern Bay", 1931, 101),
  metadata("Lantern Bay", 1958, 102),
]);
const NOT_FOUND = attempt("title_lost", "Garden Fete", 2019, "Garden Fete 2019/garden.fete.2019.mkv", true, []);

const count = <T,>(items: T[], key: (item: T) => string) =>
  items.reduce<Record<string, number>>((counts, item) => ({ ...counts, [key(item)]: (counts[key(item)] ?? 0) + 1 }), {});

// Unfiltered whatever is asked: the filter tests read the arguments sent, not the rows.
const unmatched = (files: File[]) => ({
  ignored: {},
  items: files,
  media_paths: count(files, (file) => file.media_path_id),
  next_offset: null,
  reasons: count(files, (file) => file.reason),
  total: files.length,
  waiting: files.length,
});

const attempts = (picks: unknown[], notFound: unknown[]) => (args: Record<string, unknown>) => {
  const items = args.needs_pick ? picks : args.not_found ? notFound : [];
  return { adopted_needs_pick: 0, adopted_waiting: 0, items, library_matched: 0, next_offset: null, total: items.length };
};

const MEDIA_PATH = {
  effective_methods: [],
  held: { bytes: 0, files: 0, titles: 0 },
  last_scan: null,
  path: "/media",
  placement: [],
  storage: {},
};

const answers = (files = FILES, picks: unknown[] = [PICK], notFound: unknown[] = [NOT_FOUND]): Answers => ({
  library_unmatched: unmatched(files),
  match_attempt_list: attempts(picks, notFound),
  media_path_list: {
    held: { bytes: 0, files: 0, titles: 0 },
    media_paths: ["movies", "standup"].map((id) => ({ ...MEDIA_PATH, media_path_id: id, path: `/media/${id}` })),
    tags: [],
  },
  title_list: { all: 0, items: [], media_paths: [], total: 0, next_offset: null },
  onboarding_get: { media_paths: 2, metadata: null, skipped: false, unfinished: false },
  warning_list: { items: [], total: 0, next_offset: null },
  title_search: { titles: [{ known: null, title: metadata("Home Video", 2003, 201) }] },
  library_ignore: { change: "ignored", ignored: true, media_path_id: "movies", path: "home video 03.mkv" },
  library_adopt: { adopted: [], title: { id: "title_new", ids: { imdb_id: null, tmdb_id: null, tvdb_id: null } } },
  title_refresh: { failed: [], refreshed: [] },
  library_scan: { media_paths: {} },
});

/** A section's panel: its heading, its count, its rows. */
const section = (page: Page, heading: string) => {
  const panel = page.findAll((element) => element.className === "panel").find((p) => all(p, (e) => e.tagName === "H2")[0]?.textContent === heading);
  return panel && { count: all(panel, (e) => e.className === "muted")[0]?.textContent, rows: all(panel, (e) => e.className === "disk-file") };
};

const sent = (name: string) => calls.filter((call) => call.name === name).map((call) => call.args);

test("the head counts each section, and their sum is the Unmatched tab's count", async () => {
  // "Library  1 to match · 1 not found · 7 not recognised ... [Unmatched 9]"
  const page = await mount(Library, "/?unmatched", answers());
  assert.match(page.text(), /^Library1 to match · 1 not found · 3 not recognized/);
  const tab = page.find(/^Unmatched/, "button");
  assert.equal(words(tab), "Unmatched5");
  assert.equal(tab.getAttribute("aria-pressed"), "true");
});

test("Needs a match lists each Title with what it was read as, its candidates and a search", async () => {
  // "Needs a match 1 / The Kid (1921)  movies · read as The Kid (1921) · Film  [Search for another…] / [The Kid (1921)] [The Kid (1910)] ..."
  const page = await mount(Library, "/?unmatched", answers());
  const picks = section(page, "Needs a match");
  assert.equal(picks?.count, "1");
  const [row] = picks?.rows ?? [];
  assert.match(words(row!), /^Lantern Bay \(1931\)movies · read as Lantern Bay \(1931\) · FilmSearch for another…/);
  assert.deepEqual(
    all(row!, (e) => e.className === "result").map(words),
    ["Lantern BayLantern Bay (1931) Film", "Lantern BayLantern Bay (1958) Film"],
  );
});

test("Not found lists each Title with what it was read as and Search…", async () => {
  // "Not found 1 / Garden Party 2019  movies · read as Garden Party (2019) · Film  [Search…]"
  const page = await mount(Library, "/?unmatched", answers());
  const notFound = section(page, "Not found");
  assert.equal(notFound?.count, "1");
  assert.deepEqual(notFound?.rows.map(words), ["Garden Fete 2019movies · read as Garden Fete (2019) · FilmSearch…"]);
});

test("Not recognized lists each file with its place and reason; only a video can be said to be something", async () => {
  // "home video 03.mkv  movies · No year  [Say what it is…] [Ignore…] / DVD_RIP/VIDEO_TS  standup · Disc folder  [Ignore…]"
  const page = await mount(Library, "/?unmatched", answers());
  const files = section(page, "Not recognized");
  assert.equal(files?.count, "3");
  assert.deepEqual(files?.rows.map(words), [
    "home video 03.mkvmovies · No yearSay what it is…Ignore…",
    "DVD_RIP/VIDEO_TSstandup · Disc folderIgnore…",
    "Quiet Orchard/sample.mkvmovies · Second videoSay what it is…Ignore…",
  ]);
});

test("a section with nothing is not drawn", async () => {
  // "A section with nothing is not drawn."
  const page = await mount(Library, "/?unmatched", answers(FILES, [], []));
  assert.equal(section(page, "Needs a match"), undefined);
  assert.equal(section(page, "Not found"), undefined);
  assert.ok(section(page, "Not recognized"));
  const none = await mount(Library, "/?unmatched", answers([], [PICK], []));
  assert.equal(section(none, "Not recognized"), undefined);
  assert.ok(section(none, "Needs a match"));
});

test("Place and Reason show only with more than one option, each counted", async () => {
  // "[Every place (7)] [Every reason (7)]", "each shown only with more than one option"
  const page = await mount(Library, "/?unmatched", answers());
  const options = (name: string) => [...page.find<HTMLSelectElement>(name, "select").options].map(words);
  assert.deepEqual(options("Place"), ["Every place (3)", "movies (2)", "standup (1)"]);
  assert.deepEqual(options("Reason"), ["Every reason (3)", "No year (1)", "Disc folder (1)", "Second video (1)"]);
  const one = await mount(Library, "/?unmatched", answers([FILES[0]!]));
  assert.equal(one.findAll((element) => element.tagName === "SELECT").length, 0);
});

test("a Place narrows the list and is kept in the address", async () => {
  // "The tab's address is `/?unmatched`, with On disk's `reason`, `files` and `page` parameters; its place filter becomes `place`"
  const page = await mount(Library, "/?unmatched", answers());
  await page.choose(page.find<HTMLSelectElement>("Place", "select"), "standup");
  assert.equal(page.address(), "/?unmatched&place=standup");
  assert.ok(sent("library_unmatched").some((args) => args.media_path_id === "standup"));
  const reloaded = await mount(Library, "/?unmatched&place=standup", answers());
  assert.equal(reloaded.find<HTMLSelectElement>("Place", "select").value, "standup");
});

test("a Reason narrows the list and is kept in the address", async () => {
  const page = await mount(Library, "/?unmatched&place=movies", answers());
  await page.choose(page.find<HTMLSelectElement>("Reason", "select"), "no_year");
  assert.equal(page.address(), "/?unmatched&place=movies&reason=no_year");
  assert.ok(sent("library_unmatched").some((args) => args.media_path_id === "movies" && String(args.reasons) === "no_year"));
});

test("Ignore… asks first, then calls library_ignore for that file", async () => {
  const page = await mount(Library, "/?unmatched", answers());
  const [row] = section(page, "Not recognized")!.rows;
  await page.click(all(row!, (e) => e.textContent === "Ignore…")[0]!);
  assert.deepEqual(sent("library_ignore"), []);
  await page.click(page.find("Ignore it", "button"));
  assert.deepEqual(sent("library_ignore"), [{ media_path_id: "movies", path: "home video 03.mkv" }]);
});

test("Say what it is… searches by the file's name, and a pick adopts the file as that Title", async () => {
  const page = await mount(Library, "/?unmatched", answers());
  const [row] = section(page, "Not recognized")!.rows;
  await page.click(all(row!, (e) => e.textContent === "Say what it is…")[0]!);
  assert.deepEqual(sent("title_search"), [{ kind: "film", name: "home video 03" }]);
  await page.click(page.find(/^Home Video/, "button"));
  assert.deepEqual(sent("library_adopt"), [
    {
      media_path_id: "movies",
      path: "home video 03.mkv",
      kind: "film",
      name: "Home Video",
      year: 2003,
      ids: { imdb_id: null, tmdb_id: 201, tvdb_id: null },
    },
  ]);
});

test("a candidate picked under Needs a match fills in that Title from it", async () => {
  const page = await mount(Library, "/?unmatched", answers());
  await page.click(page.find("Lantern BayLantern Bay (1958) Film", "button"));
  assert.deepEqual(sent("title_refresh"), [{ title_id: "title_pick", imdb_id: null, tmdb_id: 102, tvdb_id: null }]);
});

test("Search… under Not found searches by the name read, and a pick fills in that Title", async () => {
  const page = await mount(Library, "/?unmatched", answers());
  await page.click(page.find("Search…", "button"));
  assert.deepEqual(sent("title_search"), [{ kind: "film", name: "Garden Fete", year: 2019 }]);
  await page.click(page.find(/^Home Video/, "button"));
  assert.deepEqual(sent("title_refresh"), [{ title_id: "title_lost", imdb_id: null, tmdb_id: 201, tvdb_id: null }]);
});

test("Scan on the Unmatched tab scans every Media path", async () => {
  // "Library  1 to match · 1 not found · 7 not recognised   [Scan]"
  const page = await mount(Library, "/?unmatched", answers());
  await page.click(page.find("Scan", "button"));
  assert.deepEqual(sent("library_scan"), [{}]);
});
