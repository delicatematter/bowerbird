// pnpm test
// #1434: the Library's Unmatched tab as design #967 draws it: its sections, filters and actions.
import assert from "node:assert/strict";
import { after, mock, test } from "node:test";
import type { ComponentType } from "react";
import { all, calls, done, load, mount, refusal, settle, stopped, words, type Answers, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

type File = { media_path_id: string; path: string; reason: string; title_id?: string };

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

type Ignored = Record<string, string[]>;

// As the server answers: a removed Title's file only when asked, each count within the other filter.
const unmatched =
  (files: File[], ignored: Ignored = {}) =>
  (args: Record<string, unknown>) => {
    const asked = (args.reasons as string[] | undefined) ?? [];
    const listed = (file: File) => (asked.length ? asked.includes(file.reason) : file.reason !== "removed");
    const inPlace = (file: File) => !args.media_path_id || file.media_path_id === args.media_path_id;
    const items = files.filter((file) => listed(file) && inPlace(file));
    return {
      ignored,
      items,
      media_paths: count(files.filter(listed), (file) => file.media_path_id),
      next_offset: null,
      reasons: count(files.filter(inPlace), (file) => file.reason),
      total: items.length,
      waiting: files.filter((file) => inPlace(file) && file.reason !== "removed").length,
    };
  };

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
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
});

/** A section's panel: its heading, its count, its rows. */
const section = (page: Page, heading: string) => {
  const panel = page.findAll((element) => element.className === "panel").find((p) => all(p, (e) => e.tagName === "H2")[0]?.textContent === heading);
  return panel && { count: all(panel, (e) => e.className === "muted")[0]?.textContent, rows: all(panel, (e) => e.className === "disk-file") };
};

const sent = (name: string) => calls.filter((call) => call.name === name).map((call) => call.args);

test("the head counts each section, and their sum is the Unmatched tab's count", async () => {
  // "Library  1 to match · 1 no match · 7 not recognised ... [Unmatched 9]"
  const page = await mount(Library, "/?unmatched", answers());
  assert.match(page.text(), /^Library1 to match · 1 no match · 3 not recognized/);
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
    ["Lantern Bay (1931) Film", "Lantern Bay (1958) Film"],
  );
});

test("No match lists each Title with what it was read as and Search…", async () => {
  // "No match 1 / Garden Party 2019  movies · read as Garden Party (2019) · Film  [Search…]"
  const page = await mount(Library, "/?unmatched", answers());
  const notFound = section(page, "No match");
  assert.equal(notFound?.count, "1");
  assert.deepEqual(notFound?.rows.map(words), ["Garden Fete 2019movies · read as Garden Fete (2019) · FilmSearch…"]);
});

test("Not recognized lists each file with its place and reason; only a video can be said to be something", async () => {
  // "home video 03.mkv  movies · No year  [Say what it is…] [Ignore…] / DVD_RIP/VIDEO_TS  standup · Disc folder  [Ignore…]"
  const page = await mount(Library, "/?unmatched", answers());
  const files = section(page, "Not recognized");
  assert.equal(files?.count, "3");
  assert.deepEqual(files?.rows.map(words), [
    "home video 03.mkvmovies · No yearSay what it is…Ignore",
    "DVD_RIP/VIDEO_TSstandup · Disc folderIgnore",
    "Quiet Orchard/sample.mkvmovies · Second videoSay what it is…Ignore",
  ]);
});

test("a section with nothing is not drawn", async () => {
  // "A section with nothing is not drawn."
  const page = await mount(Library, "/?unmatched", answers(FILES, [], []));
  assert.equal(section(page, "Needs a match"), undefined);
  assert.equal(section(page, "No match"), undefined);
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

const REMOVED: File = { media_path_id: "movies", path: "Lantern Bay (1958)/lantern.mkv", reason: "removed" };

test("with a removed Title's file, the tab, the list's head and each filter read one count", async () => {
  // #1866: "the tab read 4, the list header 5 and the reason filter (5)"
  const page = await mount(Library, "/?unmatched", answers([...FILES, REMOVED], [], []));
  assert.equal(words(page.find(/^Unmatched/, "button")), "Unmatched3");
  assert.equal(section(page, "Not recognized")?.count, "3");
  const options = (name: string) => [...page.find<HTMLSelectElement>(name, "select").options].map(words);
  assert.deepEqual(options("Place"), ["Every place (3)", "movies (2)", "standup (1)"]);
  assert.deepEqual(options("Reason"), ["Every reason (3)", "No year (1)", "Disc folder (1)", "Second video (1)", "Title removed (1)"]);
  assert.ok(!page.text().includes("Lantern Bay"), "listed only under its reason");

  await page.choose(page.find<HTMLSelectElement>("Reason", "select"), "removed");
  assert.equal(section(page, "Title removed")?.count, "1");
});

test("#2444: a removed Title's kept file is under its reason's heading, linked to that Title's page", async () => {
  const kept = { ...REMOVED, title_id: "title_gone" };
  const page = await mount(Library, "/?unmatched&reason=removed", answers([...FILES, kept], [], []));
  assert.equal(section(page, "Not recognized"), undefined);
  const removed = section(page, "Title removed");
  assert.equal(removed?.count, "1");
  assert.deepEqual(removed?.rows.map(words), ["Lantern Bay (1958)/lantern.mkvTitle removedIgnore"]);
  const link = all(removed!.rows[0]!, (e) => e.tagName === "A")[0]!;
  assert.equal(words(link), "Title removed");
  assert.equal(link.getAttribute("href"), "/titles/title_gone");
});

test("#2444: a chosen reason names the list's heading", async () => {
  const page = await mount(Library, "/?unmatched&reason=no_year", answers());
  assert.equal(section(page, "Not recognized"), undefined);
  assert.deepEqual(section(page, "No year")?.rows.map(words), ["home video 03.mkvNo yearSay what it is…Ignore"]);
});

test("Ignore needs no confirm; the path is under Reason's Ignored, and Restore takes it back", async () => {
  const ignored: Ignored = {};
  const given = answers();
  given.library_unmatched = (args: Record<string, unknown>) =>
    unmatched(
      FILES.filter((file) => !ignored[file.media_path_id]?.includes(file.path)),
      ignored,
    )(args);
  given.library_ignore = (args: Record<string, unknown>) => {
    const [id, path] = [String(args.media_path_id), String(args.path)];
    ignored[id] = args.undo ? (ignored[id] ?? []).filter((p) => p !== path) : [...(ignored[id] ?? []), path];
    if (ignored[id]!.length === 0) delete ignored[id];
    return { change: args.undo ? "ignore taken back" : "ignored", ignored: !args.undo, media_path_id: id, path };
  };
  // Each step mounts afresh: the page re-reads after an action on a timer.
  const page = await mount(Library, "/?unmatched", given);
  const [row] = section(page, "Not recognized")!.rows;
  await page.click(all(row!, (e) => e.textContent === "Ignore")[0]!);
  assert.deepEqual(sent("library_ignore"), [{ media_path_id: "movies", path: "home video 03.mkv" }]);

  const after = await mount(Library, "/?unmatched", given);
  assert.equal(section(after, "Not recognized")?.count, "2");
  assert.equal(words(after.find(/^Unmatched/, "button")), "Unmatched4");
  await after.choose(after.find<HTMLSelectElement>("Reason", "select"), "ignored");
  assert.equal(after.address(), "/?unmatched&reason=ignored");
  const aside = section(after, "Ignored");
  assert.equal(aside?.count, "1");
  assert.deepEqual(aside?.rows.map(words), ["home video 03.mkvRestore"]);

  await after.click(after.find("Restore home video 03.mkv", "button"));
  assert.deepEqual(sent("library_ignore"), [{ media_path_id: "movies", path: "home video 03.mkv", undo: true }]);
  const restored = await mount(Library, "/?unmatched&reason=ignored", given);
  assert.equal(section(restored, "Ignored")?.count, "0");
});

test("the tab stays while only ignored paths are left, so an ignore can be taken back", async () => {
  const given = answers([], [], []);
  given.library_unmatched = unmatched([], { movies: ["home video 03.mkv"] });
  const page = await mount(Library, "/?unmatched", given);
  assert.equal(page.address(), "/?unmatched");
  assert.equal(words(page.find(/^Unmatched/, "button")), "Unmatched0");
  assert.ok(page.text().includes("No files to match"));
  assert.deepEqual([...page.find<HTMLSelectElement>("Reason", "select").options].map(words), ["Every reason (0)", "Ignored (1)"]);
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
  await page.click(page.find("Lantern Bay (1958) Film", "button"));
  assert.deepEqual(sent("title_refresh"), [{ title_id: "title_pick", imdb_id: null, tmdb_id: 102, tvdb_id: null }]);
});

test("Search… under No match searches by the name read, and a pick fills in that Title", async () => {
  const page = await mount(Library, "/?unmatched", answers());
  await page.click(page.find("Search…", "button"));
  assert.deepEqual(sent("title_search"), [{ kind: "film", name: "Garden Fete", year: 2019 }]);
  await page.click(page.find(/^Home Video/, "button"));
  assert.deepEqual(sent("title_refresh"), [{ title_id: "title_lost", imdb_id: null, tmdb_id: 201, tvdb_id: null }]);
});

test("Scan on the Unmatched tab scans every Media path", async () => {
  // "Library  1 to match · 1 no match · 7 not recognised   [Scan]"
  const page = await mount(Library, "/?unmatched", answers());
  await page.click(page.find("Scan", "button"));
  assert.deepEqual(sent("library_scan"), [{}]);
});

const rowButton = (row: HTMLElement, name: string) => all(row, (e) => e.tagName === "BUTTON" && words(e) === name)[0] as HTMLButtonElement;
const searchOpen = (row: HTMLElement) => all(row, (e) => e.className === "identify").length > 0;

test("#2080: Say what it is… and Ignore stay while the row's search is open; Say what it is… is pressed and a second click closes it", async () => {
  const page = await mount(Library, "/?unmatched", answers());
  const row = () => section(page, "Not recognized")!.rows[0]!;
  assert.equal(rowButton(row(), "Say what it is…").getAttribute("aria-pressed"), "false");
  await page.click(rowButton(row(), "Say what it is…"));
  assert.ok(searchOpen(row()), "the search opens in its own row");
  assert.equal(rowButton(row(), "Say what it is…").getAttribute("aria-pressed"), "true");
  assert.ok(rowButton(row(), "Ignore"));
  await page.click(rowButton(row(), "Say what it is…"));
  assert.ok(!searchOpen(row()));
  assert.equal(rowButton(row(), "Say what it is…").getAttribute("aria-pressed"), "false");
});

test("#2080: Search… and Search for another… stay, pressed, while their search is open, and a second click closes it", async () => {
  const page = await mount(Library, "/?unmatched", answers());
  for (const [heading, name] of [
    ["No match", "Search…"],
    ["Needs a match", "Search for another…"],
  ] as const) {
    const row = () => section(page, heading)!.rows[0]!;
    await page.click(rowButton(row(), name));
    assert.ok(searchOpen(row()), heading);
    assert.equal(rowButton(row(), name).getAttribute("aria-pressed"), "true", heading);
    await page.click(rowButton(row(), name));
    assert.ok(!searchOpen(row()), heading);
    assert.equal(rowButton(row(), name).getAttribute("aria-pressed"), "false", heading);
  }
});

test("#2221: a match refused for a film already held names it, and the search keeps what was typed", async () => {
  const held = "Lantern Bay (1958) is this film already: Lantern Bay (1931) has a Warning";
  const page = await mount(Library, "/?unmatched", {
    ...answers(),
    title_search: { titles: [{ known: null, title: metadata("Lantern Bay", 1958, 102) }] },
    title_refresh: () => refusal("conflict", held, 409),
  });
  const row = () => section(page, "Needs a match")!.rows[0]!;
  await page.click(rowButton(row(), "Search for another…"));
  const name = () => all(row(), (e) => e.getAttribute("aria-label") === "Name")[0] as HTMLInputElement;
  await page.type(name(), "Lantern Bay 58");
  await page.click(page.find("Search", "button"));
  await page.click(all(row(), (e) => e.tagName === "BUTTON" && /^Lantern Bay \(1958\)/.test(words(e)))[0]!);
  assert.match(words(row()), /Lantern Bay \(1958\) is this film already/);
  assert.doesNotMatch(words(row()), /title_/);
  assert.ok(searchOpen(row()), "the search stays open");
  assert.equal(name().value, "Lantern Bay 58");
});

test("#1979: Restore lists the path again at once, with no scan", async () => {
  const ignored: Ignored = { movies: ["home video 03.mkv"] };
  const given = answers();
  // As the server keeps it: the last scan's row stays, listed again once the ignore goes.
  given.library_unmatched = (args: Record<string, unknown>) =>
    unmatched(
      FILES.filter((file) => !ignored[file.media_path_id]?.includes(file.path)),
      ignored,
    )(args);
  given.library_ignore = (args: Record<string, unknown>) => {
    delete ignored[String(args.media_path_id)];
    return { change: "ignore taken back", ignored: false, media_path_id: args.media_path_id, path: args.path };
  };
  const page = await mount(Library, "/?unmatched&reason=ignored", given);
  assert.equal(words(page.find(/^Unmatched/, "button")), "Unmatched4");
  // Pages re-read a moment after an action; the clock is stepped past it.
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    await stopped(page.click(page.find("Restore home video 03.mkv", "button")));
    mock.timers.tick(1000);
    await stopped(settle());
  } finally {
    mock.timers.reset();
  }
  await settle();
  assert.equal(words(page.find(/^Unmatched/, "button")), "Unmatched5");
  assert.equal(section(page, "Ignored")?.count, "0");
  assert.deepEqual(sent("library_scan"), []);
  await page.choose(page.find<HTMLSelectElement>("Reason", "select"), "");
  assert.equal(section(page, "Not recognized")?.rows.map(words)[0], "home video 03.mkvmovies · No yearSay what it is…Ignore");
});

test("#2172: a restored film a scan would take in is listed at once as Unscanned, with its actions", async () => {
  const film: File = { media_path_id: "movies", path: "Strandtag (2019)/Strandtag (2019).mkv", reason: "unscanned" };
  const ignored: Ignored = { movies: ["Strandtag (2019)"] };
  const given = answers();
  const under = (file: File) => ignored[file.media_path_id]?.some((path) => file.path.startsWith(`${path}/`));
  given.library_unmatched = (args: Record<string, unknown>) => unmatched([...FILES, film].filter((file) => !under(file)), ignored)(args);
  given.library_ignore = (args: Record<string, unknown>) => {
    delete ignored[String(args.media_path_id)];
    return { change: "ignore taken back", ignored: false, media_path_id: args.media_path_id, path: args.path };
  };
  const page = await mount(Library, "/?unmatched&reason=ignored", given);
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    await stopped(page.click(page.find("Restore Strandtag (2019)", "button")));
    mock.timers.tick(1000);
    await stopped(settle());
  } finally {
    mock.timers.reset();
  }
  await settle();
  assert.deepEqual(sent("library_scan"), []);
  await page.choose(page.find<HTMLSelectElement>("Reason", "select"), "");
  const row = section(page, "Not recognized")?.rows.find((row) => words(row).startsWith(film.path));
  assert.equal(row && words(row), "Strandtag (2019)/Strandtag (2019).mkvmovies · UnscannedSay what it is…Ignore");
});

// #2620. Mutation: `TitleSearch` without the scroll effect: no row is scrolled to when its results come.
test("a search's results bring their file's row into view in the box that scrolls", async () => {
  const shown: Element[] = [];
  const proto = Element.prototype as { scrollIntoView?: (this: Element) => void };
  const before = proto.scrollIntoView;
  proto.scrollIntoView = function (this: Element) {
    shown.push(this);
  };
  try {
    const page = await mount(Library, "/?unmatched", answers());
    await page.click(page.find("Search…", "button"));
    await settle();
    assert.equal(shown.length, 1);
    assert.match(words(shown[0]!), /^Garden Fete 2019/);
    assert.ok(shown[0]!.matches("li.disk-file"));
    assert.ok(shown[0]!.querySelector(".results"), "its results are in that row");
  } finally {
    proto.scrollIntoView = before;
  }
});

// #2620. Mutation: `useHeldSeconds` answering undefined: no length shows before a pick.
test("a pick list shows the file's length and Shorter or Longer as Change match does", async () => {
  const listed = (minutes: number) => ({ ...metadata("Lantern Bay", 1931, 101), parts: [{ running_minutes: minutes }] });
  const pick = attempt("title_pick", "Lantern Bay", 1931, "Lantern Bay (1931)/Lantern Bay.mkv", false, [listed(131), listed(48)]);
  const page = await mount(Library, "/?unmatched", {
    ...answers(FILES, [pick], []),
    title_get: { media_files: [{ piece: null, not_found: false, running_seconds: 48 * 60 }] },
  });
  const row = section(page, "Needs a match")?.rows[0];
  const lengths = all(row!, (e) => e.className === "result").map(words);
  assert.match(lengths[0]!, /2 h 11 min · File 48 min Longer$/);
  assert.doesNotMatch(lengths[1]!, /Shorter|Longer/, "the listed 48 min is the file's own");
});
