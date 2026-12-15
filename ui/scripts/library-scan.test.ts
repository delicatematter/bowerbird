// node --test scripts/
// #1434: the Library head's scan, the Library link's Unmatched count and a Media path Warning's
// link, as design #967 has them.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { act } from "react";
import { all, calls, done, load, mount, settle, type Answers, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { Warnings } = await load<{ Warnings: ComponentType }>("pages/Warnings.tsx");
const { App } = await load<{ App: ComponentType }>("App.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");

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
  title_list: (args: Record<string, unknown>) => ({
    all: 17,
    items: [],
    media_paths: [
      { media_path_id: "movies", titles: 6 },
      { media_path_id: "series", titles: 11 },
    ],
    total: args.media_path_id === "movies" ? 6 : args.media_path_id === "series" ? 11 : 17,
    next_offset: null,
  }),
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

test("Everything's head gives the Library's totals and when it was last scanned", async () => {
  // "Total row: Titles, Files, Size → Library head on Everything: `17 titles · 47 files · 58.9 GB`"; "head: `scanned 3 h ago`"
  const page = await mount(Library, "/", answers([MOVIES, SERIES]));
  assert.match(page.text(), /^Library17 titles/);
  assert.equal(head(page), "47 files · 58.9GB · scanned 3 h ago");
});

test("a Media path tab's head gives its files, size, free space and last scan", async () => {
  // "`6 files · 9.4 GB · 450 GB free of 1 TB`"
  const page = await mount(Library, "/?media_path=movies", answers([MOVIES, SERIES]));
  assert.match(page.text(), /^Library6 of 17 titles/);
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

test("Scan scans what the tab shows, and reads Scanning… while a scan runs", async () => {
  // "Scan everything → Scan button at the end of the Library head"; "Per Media path: Scan → the same button on that Media path's tab"
  const every = await mount(Library, "/", answers([MOVIES, SERIES]));
  await every.click(every.find("Scan", "button"));
  assert.deepEqual(sent("library_scan"), [{}]);

  const page = await mount(Library, "/?media_path=movies", answers([MOVIES, SERIES]));
  await page.click(page.find("Scan", "button"));
  assert.deepEqual(sent("library_scan"), [{ media_path_id: "movies" }]);
  // "head: `scanned 3 h ago`, or `Scanning…`, or `Not scanned`"
  await act(async () => emit({ kind: "nudge", nudge: { name: "scan", media_path_id: "movies", running: true } }));
  await settle();
  const button = page.find<HTMLButtonElement>("Scanning…", "button");
  assert.equal(button.disabled, true);
  await act(async () => emit({ kind: "nudge", nudge: { name: "scan", media_path_id: "movies", running: false } }));
  await settle();
  assert.equal(page.find<HTMLButtonElement>("Scan", "button").disabled, false);
});

test("a refused scan shows its cause and the last good scan, and Scan anyway… in place of Scan", async () => {
  // "Media path tab head: the cause in trouble red, `· last good scan 2 d ago`, and Scan anyway… (same confirm) in place of Scan"
  const page = await mount(Library, "/?media_path=series", answers([MOVIES, REFUSED]));
  const trouble = page.findAll((element) => element.className === "trouble").map((element) => element.textContent);
  assert.deepEqual(trouble, ["Scan refused · 4 of 6 files missing, limit 10%"]);
  assert.match(head(page), / · last good scan \S/);
  assert.equal(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Scan").length, 0);
  await page.click(page.find("Scan anyway…", "button"));
  assert.deepEqual(sent("library_scan"), []);
  await page.click(page.find("Mark them gone", "button"));
  assert.deepEqual(sent("library_scan"), [{ media_path_id: "series", confirm_gone: true }]);
});

test("a refusal shows on its own tab, not on Everything", async () => {
  const page = await mount(Library, "/", answers([MOVIES, REFUSED]));
  assert.equal(page.findAll((element) => element.className === "trouble").length, 0);
  assert.ok(page.find("Scan", "button"));
});

const SIGNED_IN = {
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: hoursAgo(100), display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: { mode: "live", started_at: hoursAgo(1) },
};

test("the Library link counts what waits on the Unmatched tab", async () => {
  // "Page-head counts → Unmatched tab's head; their sum is the tab's count and the Library nav link's count"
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
  const link = page.find(/^Library/, "A");
  const count = all(link, (element) => element.className === "nav-count")[0];
  assert.equal(count?.textContent, "6");
  assert.equal(count?.getAttribute("aria-label"), "2 to match, 1 not found, 3 not recognized");
});

test("the Library link shows no count with nothing unmatched", async () => {
  const page = await mount(App, "/wants", answers([MOVIES], SIGNED_IN));
  assert.equal(all(page.find(/^Library/, "A"), (element) => element.className === "nav-count").length, 0);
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
