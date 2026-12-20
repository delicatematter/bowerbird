// pnpm test
// #1883: a Warning that takes no answer still carries what a person does about it on its row.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, refusal, words, type Answers, type Page } from "./page.ts";

after(done);

const { Warnings } = await load<{ Warnings: ComponentType }>("pages/Warnings.tsx");
const { WARNING_KIND_LABEL } = await load<{ WARNING_KIND_LABEL: Record<string, string> }>("words.ts");

const base = {
  answers: [],
  message: "",
  parts: [],
  paths: [],
  raised_at: "2026-01-01T00:00:00Z",
  reason: null,
  titles: [],
  want_id: null,
  title_want: null,
};

const TITLE = {
  id: "title_copper",
  ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null },
  kind: "show",
  name: "Copper Fields",
  needs_pick: false,
  profile_id: "hd",
  year: 2019,
};

const mediaPath = (refused: object | undefined) => ({
  effective_methods: [],
  held: { bytes: 0, files: 10, titles: 10 },
  last_scan: null,
  media_path_id: "films",
  path: "/media/films",
  placement: [],
  storage: {},
  ...(refused ? { refused } : {}),
});

const TOO_MANY = { at: "2026-01-01T00:00:00Z", cause: "too_many_gone", gone: 6, recorded: 10, max_gone: "10%", hint: "", reason: "" };
const MISSING = { at: "2026-01-01T00:00:00Z", cause: "missing", hint: "", reason: "the folder is not there" };

const answers = (warnings: object[], refused?: object, more: Answers = {}): Answers => ({
  warning_list: (args: Record<string, unknown>) =>
    args.dismissed ? { items: [], total: 0, next_offset: null } : { items: warnings, total: warnings.length, next_offset: null },
  media_path_list: { held: { bytes: 0, files: 10, titles: 10 }, media_paths: [mediaPath(refused)], tags: [] },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  config_list: { kinds: [{ kind: "tracker", folder: "config/trackers", items: [] }] },
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  ...more,
});

const refusedWarning = {
  ...base,
  id: "warning_refused",
  kind: "scan_refused",
  media_path_id: "films",
  reason: "6 of 10 media files are missing from disk with no new file for their Part, more than max_gone (10%)",
};

const sent = (name: string) => calls.filter((call) => call.name === name).map((call) => call.args);

/** A row's buttons and links under its facts: its answers and actions. */
const actions = (row: Element) =>
  [...row.querySelectorAll(".warning-answers button, .warning-answers a")].filter((element) => !element.classList.contains("help-mark")).map((element) => words(element));

const rows = (page: Page) => page.findAll((element) => element.tagName === "LI" && element.classList.contains("warning"));

test("a refused scan's row reads its numbers and runs Scan anyway with its confirm", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers([refusedWarning], TOO_MANY));
  assert.match(page.text(), /Reason6 of 10 files not found · limit 10% · nothing removed/);
  await page.click(page.find("Scan anyway…", "BUTTON"));
  assert.deepEqual(sent("library_scan"), [], "the confirm asks first");
  await page.click(page.find("Mark them gone", "BUTTON"));
  assert.deepEqual(sent("library_scan"), [{ media_path_id: "films", confirm_gone: true }]);
});

test("a refused scan with nothing to confirm offers Scan for once the folder is back", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers([refusedWarning], MISSING));
  assert.deepEqual(actions(rows(page)[0]), ["Scan"]);
  await page.click(page.find("Scan", "BUTTON"));
  assert.deepEqual(sent("library_scan"), [{ media_path_id: "films" }]);
});

const RELEASE = "Copper.Fields.2019.1080p.WEB-DL-X";

const incomplete = {
  ...base,
  id: "warning_short",
  kind: "file_incomplete",
  title: TITLE,
  parts: [{ id: "part_s1e2", season: 1, number: 2 }],
  paths: ["Copper Fields/Season 01/Copper Fields S01E02.mkv"],
  reason: "0B of 1.2GB",
  title_want: { id: "want_1", state: "searching" },
};

test("an incomplete file's row shows its Want and picks a Release for its episode", async () => {
  const page = await mount(
    Warnings,
    "/settings/warnings",
    answers([incomplete], undefined, {
      release_list: {
        out: true,
        releases: [{ best: true, held: false, indexer_id: "t", name: RELEASE, pickable: true, quality: { resolution: "1080p", source: "web_dl", modifier: null }, ruled_out: null, seeders: 9, size: "2GB" }],
        unsearched: [],
      },
      want_search: { jobs: [{ id: "job_1" }], part_ids: ["part_s1e2"], not_searched: null, widened: [] },
    }),
  );
  assert.deepEqual(actions(rows(page)[0]), ["Searching", "Pick Release"]);
  await page.click(page.find("Pick Release", "BUTTON"));
  assert.deepEqual(sent("release_list"), [{ title_id: "title_copper", season: 1, episode: 2 }]);
  await page.click(page.find("Take", "BUTTON"));
  assert.deepEqual(sent("want_search"), [{ title_id: "title_copper", release_name: RELEASE }]);
});

// #2983, mutation: `refused` keeping `statusText` as the message (HTTP/2 has none): the box reads empty; `ErrorBox`
// drawing `ErrorWords`: it reads "Error" with a `?`.
test("Pick Release met by a proxy's bodiless 503 reads Unavailable and its status, in full and with no ?", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers([incomplete], undefined, { release_list: () => new Response("no available server", { status: 503 }) }));
  await page.click(page.find("Pick Release", "BUTTON"));
  const box = page.findAll((element) => element.classList.contains("error-box"))[0];
  assert.equal(words(box), "Unavailable: HTTP 503");
  assert.equal(box.querySelector(".help-mark"), null);
});

// #2983, mutation: `ErrorBox` drawing `ErrorWords`: an unavailable Tracker reads "Unavailable" with its message behind a `?`.
test("a refused Pick Release shows the server's message as text", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers([incomplete], undefined, { release_list: () => refusal("unavailable", "tracker t: timed out", 503) }));
  await page.click(page.find("Pick Release", "BUTTON"));
  const box = page.findAll((element) => element.classList.contains("error-box"))[0];
  assert.equal(words(box), "Tracker t: timed out");
  assert.equal(box.querySelector(".help-mark"), null);
});

/** A hand copy of `WarningKind::answers`. */
const ANSWERS: Record<string, string[]> = {
  still_wanted: ["keep", "cancel"],
  file_gone: ["want", "remove"],
  file_incomplete: ["want"],
  videos_beside: ["keep"],
  parts_unlisted: ["keep"],
  read_only: ["keep"],
};

/** Kinds whose row also acts through another operation, with or without an answer. */
const ACTS = ["scan_refused", "file_incomplete", "no_match"];

test("every Warning kind that can be acted on has its action on its row, and no row claims an answer it lacks", async () => {
  const kinds = Object.keys(WARNING_KIND_LABEL);
  const warnings = kinds.map((kind) => ({
    ...base,
    id: `warning_${kind}`,
    kind,
    answers: ANSWERS[kind] ?? [],
    title: TITLE,
    want_id: kind === "still_wanted" || kind === "no_match" ? "want_1" : null,
    media_path_id: kind === "scan_refused" || kind === "read_only" ? "films" : undefined,
  }));
  const page = await mount(Warnings, "/settings/warnings", answers(warnings, TOO_MANY));
  const shown = rows(page);
  assert.equal(shown.length, kinds.length);
  kinds.forEach((kind, at) => {
    const acted = (ANSWERS[kind] ?? []).length > 0 || ACTS.includes(kind);
    assert.equal(actions(shown[at]).length > 0, acted, `${kind}: ${actions(shown[at])}`);
  });
  assert.doesNotMatch(page.text(), /to answer/i);
});

// #2221: a scan's unreadable file, on a Title taken in from disk with no match.
const unreadable = {
  ...base,
  id: "warning_unreadable",
  kind: "file_incomplete",
  answers: ["want"],
  title: { ...TITLE, id: "title_moss", kind: "film", name: "Moss Hollow", year: 1987, ids: { imdb_id: null, tmdb_id: null, tvdb_id: null }, profile_id: null },
  parts: [{ id: "part_moss", season: null, number: null }],
  paths: ["Moss Hollow (1987)/Moss.Hollow.1987.mkv"],
  reason: "unreadable",
};

test("an unreadable file's Warning reads Unreadable, the word its card uses, and offers an action", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers([unreadable], undefined, { warning_answer: { warning: unreadable, want_id: "want_2", title_removed: false } }));
  const row = rows(page)[0];
  assert.deepEqual([...row.querySelectorAll(".pill-trouble")].map(words), ["Unreadable"]);
  assert.deepEqual(actions(row), ["Want it again"]);
  await page.click(page.find("Want it again", "BUTTON"));
  assert.deepEqual(sent("warning_answer"), [{ warning_id: "warning_unreadable", answer: "want" }]);
});

// #2815: a Want whose ids found nothing three tries in a row.
const noMatch = {
  ...base,
  id: "warning_no_match",
  kind: "no_match",
  title: { ...TITLE, kind: "film", name: "Bill Burr: Comedy Central Presents", year: 2003 },
  want_id: "want_burr",
  reason: "tmdb:693423, imdb:tt0476972",
};

test("a Want's No match row names the ids tried and links to its Want to match by hand", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers([noMatch]));
  const row = rows(page)[0];
  assert.deepEqual([...row.querySelectorAll(".pill-trouble")].map(words), ["No match"]);
  assert.match(words(row), /Triedtmdb:693423, imdb:tt0476972/);
  assert.deepEqual(actions(row), ["Match by hand"]);
  assert.equal(row.querySelector(".warning-answers a")?.getAttribute("href"), "/wants/want_burr");
});
