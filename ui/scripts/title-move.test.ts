// pnpm test
// #2128: the Title head's Move to… opens title_move's plan, with each file's size and how it
// moves, and Move applies the move it showed. A refused plan shows each refusal's word and reason.
// #2194: it opens as a panel of the page with no Media path chosen.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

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
const TITLE = { id: TITLE_ID, ids: IDS, kind: "film", name: "Quillmere", needs_pick: false, never_upgrade: false, profile_id: "hd", removed: false, tags: [], year: 2019 };
const title_get = {
  ...counts, bytes: 4 * GB, downloads: [], file_gone: [], held: true, jobs: [], media_files: [FILE], not_found: 0, resolution: null,
  seasons: [{ ...counts, bytes: 4 * GB, first_out_date: "2019-01-01", last_out_date: "2019-01-01", parts: [part], parts_total: 1, season: null }],
  title: TITLE, unchecked: null, upgrades: [], upgrading: false, want: null,
};
const FILES = [
  { path: "Quillmere (2019)/Quillmere (2019).en.srt", bytes: 41_000, method: "copy", seeding: false },
  { path: "Quillmere (2019)/Quillmere (2019).mkv", bytes: 4 * GB, method: "copy", seeding: true },
];

/** `title_move`'s answer for `to`: `archive` is on another filesystem, `cold` is full. */
function plan(to: string, applied: boolean) {
  const full = to === "cold";
  return {
    title: TITLE, from: "films", to, offered: ["archive", "cold"], by_rules: "archive", folder: "Quillmere (2019)",
    copies: true, files: FILES, needs_bytes: 4 * GB + 41_000, free_bytes: full ? 2 * GB : 900 * GB,
    deletes_folder: "/media/films/Quillmere (2019)",
    refused: full ? [{ cause: "no_room", reason: "the copy needs 4.00GB, Media path cold has 2.00GB free" }] : [],
    applied, task_ids: applied ? ["task_1", "task_2"] : [],
  };
}

function answers(): Answers {
  return {
    title_get,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {} },
    title_move: (args: Record<string, unknown>) => plan((args.media_path_id as string | undefined) ?? "archive", !args.plan),
  };
}

const open = () => mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers());
const moves = () => calls.filter((call) => call.name === "title_move").map((call) => call.args);

const select = (page: Page) => page.findAll((element) => element.matches(".panel select"))[0] as HTMLSelectElement;

// Mutation: `chosen` starting at `plan.to`: the select reads archive and Move is on.
test("Move to… opens with no Media path chosen, and Move stays off until one is", async () => {
  const page = await open();
  await page.click(page.find("Move to…", "button"));
  assert.deepEqual(moves(), [{ title_id: TITLE_ID, plan: true }]);
  assert.equal(select(page).value, "");
  assert.equal(page.find<HTMLButtonElement>("Move", "button").disabled, true);
  const heads = page.findAll((element) => element.matches(".confirm th")).map(words);
  assert.deepEqual(heads, ["File", "Size"], "how a file moves depends on where");
  assert.doesNotMatch(page.text(), /Deletes/);

  await page.choose(select(page), "archive");
  assert.equal(page.find<HTMLButtonElement>("Move", "button").disabled, false);
});

// Mutation: the `htmlFor` dropped from the select's label: no label names it.
test("the Media path select has a name", async () => {
  const page = await open();
  await page.click(page.find("Move to…", "button"));
  const named = page.findAll((element) => element instanceof HTMLLabelElement && element.htmlFor === select(page).id);
  assert.deepEqual(named.map(words), ["Media path"]);
});

// Mutation: `HeadActions` drawing the Move panel in the head row: it is no longer the page's own panel.
test("Move to opens a panel of the page, under the head, and Keep closes it", async () => {
  const page = await open();
  const opener = page.find<HTMLButtonElement>("Move to…", "button");
  opener.focus();
  await page.click(opener);
  assert.equal(opener.getAttribute("aria-pressed"), "true");
  const panel = select(page).closest("section.panel");
  assert.ok(panel && panel.parentElement?.tagName === "ARTICLE", "the panel sits in the page, not in the head");
  const keep = page.find<HTMLButtonElement>("Keep", "button");
  keep.focus();
  await page.click(keep);
  assert.equal(page.findAll((element) => element.matches(".panel select")).length, 0);
  assert.equal(opener.getAttribute("aria-pressed"), "false");
  assert.equal(document.activeElement, opener, "focus back on Move to…");
});

// Mutation: `apply` sending no `files`: the apply's args lack the plan's files.
test("Move to… shows each file's size and method, and Move applies the move it showed", async () => {
  const page = await open();
  await page.click(page.find("Move to…", "button"));
  await page.choose(select(page), "archive");
  assert.deepEqual(moves(), [{ title_id: TITLE_ID, plan: true }, { title_id: TITLE_ID, plan: true, media_path_id: "archive" }]);
  const rows = page.findAll((element) => element.matches(".confirm tbody tr")).map((row) => [...row.children].map(words));
  assert.deepEqual(rows, [
    ["Quillmere (2019)/Quillmere (2019).en.srt", "41KB", "Copy"],
    ["Quillmere (2019)/Quillmere (2019).mkv Seeding", "4GB", "Copy"],
  ]);
  const options = page.findAll((element) => element.matches(".confirm option")).map(words);
  assert.deepEqual(options, ["archive · By rules", "cold"], "None leaves once a Media path is chosen");
  assert.match(page.text(), /Deletes\s*\/media\/films\/Quillmere \(2019\)/);

  await page.click(page.find("Move", "button"));
  assert.deepEqual(moves().at(-1), { title_id: TITLE_ID, media_path_id: "archive", files: FILES });
  assert.equal(page.findAll((element) => element.matches(".confirm")).length, 0, "the panel closes once moved");
});

// Mutation: the refusals list left out: no "No room" in the confirm.
test("a refused Media path shows its word and reason, and Move stays off", async () => {
  const page = await open();
  await page.click(page.find("Move to…", "button"));
  await page.choose(select(page), "cold");
  assert.deepEqual(moves().at(-1), { title_id: TITLE_ID, plan: true, media_path_id: "cold" });
  const refused = page.findAll((element) => element.matches(".confirm li")).map(words);
  assert.deepEqual(refused, ["No room the copy needs 4.00GB, Media path cold has 2.00GB free"]);
  assert.equal(page.find<HTMLButtonElement>("Move", "button").disabled, true);
});

// #2617. Mutation: `MoveTo` calling `useFocusBack()` with no `onClose`: the panel stays open.
test("Escape closes the Move panel from the opener's focus, before a Media path is chosen", async () => {
  const page = await open();
  const opener = page.find<HTMLButtonElement>("Move to…", "button");
  await page.click(opener);
  opener.focus();
  await page.press(opener, "Escape");
  assert.equal(page.findAll((element) => element.matches(".panel select")).length, 0);
  assert.equal(opener.getAttribute("aria-pressed"), "false");
});
