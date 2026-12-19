// pnpm test
// #1434: the Library head's scan and a Media path Warning's link, as design #967 has them;
// #1830: the Library link carries no count.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { act, createElement, Fragment } from "react";
import { calls, done, load, mount, settle, stepped, words, type Answers, type Page } from "./page.ts";
import { listed, titleList } from "./listed.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { Warnings } = await load<{ Warnings: ComponentType }>("pages/Warnings.tsx");
const { App } = await load<{ App: ComponentType }>("App.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");
const { Notice } = await load<{ Notice: ComponentType }>("notice.tsx");

const GB = 1_000_000_000;
const hoursAgo = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();

const mediaPath = (id: string, more: object) => ({
  effective_methods: [],
  held: { bytes: 0, files: 0, titles: 0 },
  last_scan: null,
  media_path_id: id,
  path: `/media/${id}`,
  placement: [],
  storage: {},
  ...more,
});

const lastScan = (at: string) => ({ adopted: 0, at, gone: 0, known: 0, seconds: 1, unmatched: 0 });

const MOVIES = mediaPath("movies", {
  held: { bytes: 9.4 * GB, files: 6, titles: 6 },
  last_scan: lastScan(hoursAgo(3)),
  free: "450.412345678GB",
  total: "994.7GB",
});
const SERIES = mediaPath("series", { held: { bytes: 49.5 * GB, files: 41, titles: 11 }, last_scan: lastScan(hoursAgo(5)) });

const REFUSED = mediaPath("series", {
  held: { bytes: 49.5 * GB, files: 41, titles: 11 },
  last_scan: lastScan(hoursAgo(48)),
  refused: { at: hoursAgo(1), hint: "", reason: "", cause: "too_many_gone", gone: 4, recorded: 6, max_gone: "10%" },
});

const empty = { items: [], total: 0, next_offset: null };

const answers = (mediaPaths: object[], more: Answers = {}): Answers => ({
  media_path_list: { held: { bytes: 58.9 * GB, files: 47, titles: 17 }, media_paths: mediaPaths, tags: [] },
  // 6 films under movies, 11 shows under series.
  title_list: titleList(
    Array.from({ length: 17 }, (_, n) => (n < 6 ? listed(`title_${n}`, n, { media_path_id: "movies" }) : listed(`title_${n}`, n, { media_path_id: "series", title: { kind: "show" } }))),
    ["movies", "series"],
  ),
  onboarding_get: { media_paths: 2, metadata: null, skipped: false, unfinished: false },
  warning_list: empty,
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, ...empty },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  ...more,
});

/** The head's words beside the title, before its button. */
const head = (page: Page) => page.findAll((element) => element.className === "library-scan-state")[0]?.textContent ?? "";

const sent = (name: string) => calls.filter((call) => call.name === name).map((call) => call.args);

const nudged = (media_path_id: string, running: boolean) =>
  stepped(() => act(async () => emit({ kind: "nudge", nudge: { name: "scan", media_path_id, running } })));

/** `media_path_list` as the server serves it now: `scanning` while `running` holds `movies`. */
function served() {
  const now = { running: false, last: hoursAgo(3) };
  const list = () => ({
    held: { bytes: 58.9 * GB, files: 47, titles: 17 },
    media_paths: [{ ...MOVIES, scanning: now.running, last_scan: lastScan(now.last) }, SERIES],
    tags: [],
  });
  return { now, list };
}

test("Everything's head gives the Library's totals and when it was last scanned", async () => {
  // "Total row: Titles, Files, Size → Library head on Everything: `17 titles · 47 files · 58.9 GB`"; "head: `scanned 3 h ago`"
  const page = await mount(Library, "/", answers([MOVIES, SERIES]));
  assert.match(page.text(), /^Library17 Titles/);
  assert.equal(head(page), "47 files · 58.9GB · scanned 5 h ago");
});

test("a Media path tab's head gives its files, size, free space and last scan", async () => {
  // "`6 files · 9.4 GB · 450 GB free of 1 TB`"
  const page = await mount(Library, "/?media_path=movies", answers([MOVIES, SERIES]));
  assert.match(page.text(), /^Library6 of 17 Titles/);
  assert.equal(head(page), "6 files · 9.4GB · 450GB free of 995GB · scanned 3 h ago");
});

test("an empty file's size reads 0B", async () => {
  const one = mediaPath("movies", { held: { bytes: 0, files: 1, titles: 1 }, last_scan: lastScan(hoursAgo(3)) });
  const page = await mount(Library, "/?media_path=movies", answers([one, SERIES]));
  assert.equal(head(page), "1 file · 0B · scanned 3 h ago");
});

test("a Media path never scanned reads Not scanned", async () => {
  const page = await mount(Library, "/?media_path=movies", answers([{ ...MOVIES, last_scan: null }, SERIES]));
  assert.match(head(page), / · Not scanned$/);
});

test("Scan scans what the tab shows, and reads Running while a scan runs", async () => {
  // "Scan everything → Scan button at the end of the Library head"; "Per Media path: Scan → the same button on that Media path's tab"
  const every = await mount(Library, "/", answers([MOVIES, SERIES]));
  await every.click(every.find("Scan", "button"));
  assert.deepEqual(sent("library_scan"), [{}]);

  const server = served();
  const page = await mount(Library, "/?media_path=movies", answers([], { media_path_list: server.list }));
  await stepped(() => page.click(page.find("Scan", "button")));
  assert.deepEqual(sent("library_scan"), [{ media_path_id: "movies" }]);
  server.now.running = true;
  await nudged("movies", true);
  const button = page.find<HTMLButtonElement>("Running", "button");
  assert.equal(button.disabled, true);
  server.now.running = false;
  await nudged("movies", false);
  assert.equal(page.find<HTMLButtonElement>("Scan", "button").disabled, false);
});

// #2434: after onboarding's First scan the head kept the scan before it until a reload.
test("with the Library open, a scan's start and end Nudges move the head's word and time", async () => {
  const server = served();
  const page = await mount(Library, "/?media_path=movies", answers([], { media_path_list: server.list }));
  assert.match(head(page), / · scanned 3 h ago$/);
  assert.ok(page.find("Scan", "button"));

  server.now.running = true;
  await nudged("movies", true);
  assert.ok(page.find("Running", "button"));

  server.now.running = false;
  server.now.last = hoursAgo(0);
  await nudged("movies", false);
  assert.match(head(page), / · scanned just now$/);
  assert.ok(page.find("Scan", "button"));
});

// #2434: the start Nudge came before the page did; the served `scanning` still says so.
test("a Library opened while a scan runs reads Running", async () => {
  const server = served();
  server.now.running = true;
  const page = await mount(Library, "/?media_path=movies", answers([], { media_path_list: server.list }));
  assert.equal(page.find<HTMLButtonElement>("Running", "button").disabled, true);
  const every = await mount(Library, "/", answers([], { media_path_list: server.list }));
  assert.equal(every.find<HTMLButtonElement>("Running", "button").disabled, true);
});

test("a refused scan shows its cause and the last good scan, and Scan anyway… in place of Scan", async () => {
  // "Media path tab head: the cause in trouble red, `· last good scan 2 d ago`, and Scan anyway… (same confirm) in place of Scan"
  const page = await mount(Library, "/?media_path=series", answers([MOVIES, REFUSED]));
  const trouble = page.findAll((element) => element.className === "trouble").map((element) => element.textContent);
  assert.deepEqual(trouble, ["Scan refused · 4 of 6 files not found · limit 10% · nothing removed"]);
  assert.match(head(page), / · last good scan \S/);
  assert.equal(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Scan").length, 0);
  await page.click(page.find("Scan anyway…", "button"));
  assert.deepEqual(sent("library_scan"), []);
  await page.click(page.find("Mark them gone", "button"));
  assert.deepEqual(sent("library_scan"), [{ media_path_id: "series", confirm_gone: true }]);
});

// #1900: its Warning dismissed, a refusal still shows wherever Scan covers its Media path.
test("a refusal shows by name on Everything and on Unmatched, and Scan stays", async () => {
  const page = await mount(Library, "/", answers([MOVIES, REFUSED]));
  assert.equal(head(page), "47 files · 58.9GB · Scan refused: series");
  assert.ok(page.find("Scan", "button"));
  const waiting = { ignored: {}, items: [], media_paths: { movies: 3 }, next_offset: null, reasons: { no_year: 3 }, total: 3, waiting: 3 };
  const unmatched = await mount(Library, "/?unmatched", answers([MOVIES, REFUSED], { library_unmatched: waiting }));
  assert.equal(head(unmatched), "Scan refused: series");
});

test("Scan on Everything refused again, its Warning dismissed, reads the refusal", async () => {
  const page = await mount(
    Library,
    "/",
    answers([{ ...MOVIES, last_scan: lastScan(hoursAgo(0)) }, REFUSED], {
      library_scan: { started_at: hoursAgo(0), media_paths: ["series"] },
    }),
  );
  await page.click(page.find("Scan", "button"));
  await act(async () => emit({ kind: "nudge", nudge: { name: "scan", media_path_id: "series", running: false } }));
  await settle();
  assert.deepEqual(sent("library_scan"), [{}]);
  assert.equal(head(page), "47 files · 58.9GB · Scan refused: series");
  assert.doesNotMatch(page.text(), /just now/);
});

// #2463: on a small Library the button read Running for a moment at most, and nothing else said Scan ran.
// Mutation: ScanButton never calls `sayScanEnded`: no notice, and the last check fails.
test("Scan says Scanned in the notice with what it found once the scan ends", async () => {
  const started = hoursAgo(0);
  let movies = { ...MOVIES, scanning: false };
  const page = await mount(
    () => createElement(Fragment, null, createElement(Library), createElement(Notice)),
    "/?media_path=movies",
    answers([], {
      media_path_list: () => ({ held: { bytes: 58.9 * GB, files: 47, titles: 17 }, media_paths: [movies, SERIES], tags: [] }),
      library_scan: { started_at: started, media_paths: ["movies"] },
    }),
  );
  const notice = () => page.findAll((element) => element.classList.contains("action-notice")).map(words);
  await stepped(() => page.click(page.find("Scan", "button")));
  movies = { ...movies, scanning: true };
  await nudged("movies", true);
  assert.deepEqual(notice(), [], "nothing said while it runs");
  movies = { ...MOVIES, scanning: false, last_scan: { ...lastScan(started), adopted: 2, known: 4 } };
  await nudged("movies", false);
  assert.deepEqual(notice(), ["Scanned movies · 4 known, 2 new"]);
});

test("Everything reads its oldest scan, not the newest", async () => {
  const page = await mount(Library, "/", answers([{ ...MOVIES, last_scan: lastScan(hoursAgo(0)) }, SERIES]));
  assert.equal(head(page), "47 files · 58.9GB · scanned 5 h ago");
  const never = await mount(Library, "/", answers([MOVIES, { ...SERIES, last_scan: null }]));
  assert.match(head(never), / · Not scanned$/);
});

const SIGNED_IN = {
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: hoursAgo(100), display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: { hard_errors: [], mode: "live", started_at: hoursAgo(1) },
};

test("the Library link carries no count, with things waiting on the Unmatched tab", async () => {
  const page = await mount(
    App,
    "/wants",
    answers([MOVIES], {
      ...SIGNED_IN,
      library_unmatched: { ignored: {}, items: [], media_paths: { movies: 3 }, next_offset: null, reasons: { no_year: 3 }, total: 3, waiting: 3 },
      match_attempt_list: (args: Record<string, unknown>) => ({
        adopted_needs_pick: 0,
        adopted_waiting: 0,
        library_matched: 0,
        items: [],
        next_offset: null,
        total: args.needs_pick ? 2 : 1,
      }),
    }),
  );
  assert.equal(words(page.find(/^Library/, "A")), "Library");
});

test("a Media path Warning links to that Media path's tab", async () => {
  // "Warnings: a Media path Warning links to `/settings/disk` → links to that Media path's tab, `/?media_path=<id>`"
  const warning = {
    answers: [],
    id: "warning_1",
    kind: "scan_refused",
    media_path_id: "series",
    message: "",
    parts: [],
    paths: [],
    raised_at: hoursAgo(1),
    reason: "4 of 6 files missing",
    want_id: null,
  };
  const page = await mount(Warnings, "/settings/warnings", answers([MOVIES, REFUSED], { warning_list: { items: [warning], total: 1, next_offset: null } }));
  const link = page.find("series", "A");
  assert.equal(link.getAttribute("href"), "/?media_path=series");
  await page.click(link);
  assert.equal(page.address(), "/?media_path=series");
});
