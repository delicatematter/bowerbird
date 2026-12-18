// pnpm test
// #2660: Settings > Organizer marks Titles for a Profile, a move or a removal; nothing is sent before Apply, which
// queues the whole list with task_add and shows each refusal on its row.
import assert from "node:assert/strict";
import { after, beforeEach, test } from "node:test";
import { act, type ComponentType } from "react";
import { calls, done, load, mount, settle, words, type Answers, type Page } from "./page.ts";

after(done);

const { Organizer } = await load<{ Organizer: ComponentType }>("pages/Organizer.tsx");

const GB = 1_000_000_000;
const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const IDS = { imdb_id: null, tmdb_id: null, tvdb_id: null };

function row(id: string, name: string, more: { kind?: string; profile?: string; path?: string; gb?: number; genre?: string } = {}) {
  const { kind = "film", profile = "hd", path = "films", gb = 10, genre = "Drama" } = more;
  return {
    ...counts,
    title: { id, ids: IDS, kind, name, genre, needs_pick: false, never_upgrade: false, profile_id: profile, removed: false, tags: [], year: 2001, rating: 7.1 },
    bytes: gb * GB, downloads: [], held: true, not_found: 0, resolution: "1080p", unchecked: null, upgrading: false, want_state: "available",
    media_path_id: path, added_at: "2026-01-01T00:00:00Z", hdr: "sdr", per_hour: 5 * GB, target: 4 * GB,
  };
}

const ROWS = [
  row("title_amber", "Amber Coast"),
  row("title_birch", "Birch Lane", { profile: "uhd", gb: 40 }),
  row("title_cedar", "Cedar Hall", { kind: "show", path: "shows", gb: 100 }),
  row("title_dusk", "Dusk Ward", { genre: "Horror", gb: 5 }),
];

const mediaPath = (id: string, free: string) => ({
  covered_by: [], default_for: [], effective_methods: [], free, held: { bytes: 0, files: 0, titles: 0 }, media_path_id: id,
  path: `/srv/${id}`, placement: [], remove_refused: [], scanning: false, storage: {}, takes_untagged: [], total: "4TB",
});

function answers(more: Answers = {}): Answers {
  return {
    title_list: { items: ROWS, total: ROWS.length, next_offset: null, all: ROWS.length, media_paths: [] },
    profile_list: {
      new_want_profile_id: "hd", remove_refused: {}, titles: {},
      profiles: ["uhd", "hd"].map((id) => ({ id, tolerance: "10%", levels: [], item: { levels: [] }, choose_after: "1h", description: null, origin: "builtin" })),
    },
    // films and shows share one disk: the same free bytes.
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, tags: [], media_paths: [mediaPath("films", "1TB"), mediaPath("shows", "1TB"), mediaPath("archive", "2TB")] },
    settings_get: { fields: [], origins: {}, restarting: false, values: { engine: { delete_removed_files: true } } },
    task_list: run([], null),
    ...more,
  };
}

/** `task_list`'s answer with `titles`: each Title's counts, and the Task running. */
function run(titles: { title_id: string; tasks: number; done: number; failed: number; reason?: string }[], running: object | null) {
  return {
    items: [], total: 0, next_offset: null, queued: 0, running, done: 0, failed: 0, canceled: 0,
    titles: titles.map((counts) => ({ reason: null, ...counts })),
  };
}

const open = (more?: Answers) => mount(Organizer, "/settings/organizer", answers(more));
const titleOf = (page: Page, name: string) =>
  page.findAll((element) => element.matches(".organizer-title") && words(element).startsWith(name))[0];
const rowOf = (page: Page, name: string) => titleOf(page, name).closest("[data-row]") as HTMLElement;
const cell = (page: Page, name: string, label: string) => rowOf(page, name).querySelector<HTMLElement>(`[aria-label="${label}"]`) as HTMLElement;
const apply = (page: Page) => page.findAll((element) => element.matches("button.dense-apply"))[0] as HTMLButtonElement;
const foot = (page: Page, key: string) => words(page.findAll((element) => element.dataset.foot === key)[0]);
const READS = ["title_list", "profile_list", "media_path_list", "settings_get", "task_list"];
const sent = () => calls.filter((call) => !READS.includes(call.name));

beforeEach(() => localStorage.clear());

// Mutation: `marked` keeps a mark on a second click (no `all` check): the clear fails.
test("a click marks a Profile, a second click clears it, and nothing is sent", async () => {
  const page = await open();
  assert.equal(page.findAll((element) => element.matches("h1")).map(words).join(), "Organizer");
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  assert.equal(cell(page, "Amber Coast", "Profile uhd").getAttribute("aria-pressed"), "true");
  assert.equal(words(apply(page)), "Apply · 1 Profile");
  assert.equal(foot(page, "profile:uhd"), "uhd 1 → 2 40GB → 50GB");
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  assert.equal(apply(page).disabled, true);
  assert.deepEqual(sent(), []);
});

// Mutation: the `keepMarks` effect dropped: the second mount reads no mark.
test("marks survive a reload in the same browser", async () => {
  const first = await open();
  await first.click(cell(first, "Dusk Ward", "Remove"));
  const again = await open();
  assert.equal(cell(again, "Dusk Ward", "Remove").getAttribute("aria-pressed"), "true");
  assert.equal(words(apply(again)), "Apply · 1 removal 5GB");
});

// Mutation: `pickRange` adds only the clicked row: two are picked, not three.
test("a click and a Shift-click pick a range, and a key marks every picked row", async () => {
  const page = await open();
  await page.click(titleOf(page, "Amber Coast"));
  await act(async () => titleOf(page, "Cedar Hall").dispatchEvent(new MouseEvent("click", { bubbles: true, shiftKey: true })));
  await settle();
  await page.press(page.findAll((element) => element.matches(".dense-scroll"))[0], "2");
  assert.match(page.text(), /3 picked/);
  for (const name of ["Amber Coast", "Birch Lane", "Cedar Hall"]) {
    assert.equal(rowOf(page, name).classList.contains("dense-picked"), true, name);
  }
  assert.equal(words(apply(page)), "Apply · 2 Profiles");
});

// Mutation: `passes` ignores `kind`: four rows stay.
test("filters narrow the list and Clear filters brings it back", async () => {
  const page = await open();
  await page.choose(page.find("Kind", "SELECT") as HTMLSelectElement, "show");
  assert.equal(page.findAll((element) => element.matches("[data-row]")).length, 1);
  await page.choose(page.find("Kind", "SELECT") as HTMLSelectElement, "");
  await page.choose(page.find("Genre", "SELECT") as HTMLSelectElement, "Horror");
  assert.deepEqual(page.findAll((element) => element.matches(".organizer-title")).map(words), ["Dusk Ward 2001"]);
  await page.click(page.find("Clear filters", "BUTTON"));
  assert.equal(page.findAll((element) => element.matches("[data-row]")).length, 4);
});

// Mutation: `changesOf` puts removals first: the order differs.
test("Apply lists the three groups, the confirmation covers the removals, and one task_add carries them in order", async () => {
  const page = await open({ task_add: { items: [{ task_ids: ["task_1"], refused: null }, { task_ids: [], refused: "no room on archive" }, { task_ids: ["task_3"], refused: null }] } });
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  await page.click(cell(page, "Birch Lane", "Media path archive"));
  await page.click(cell(page, "Dusk Ward", "Remove"));
  assert.equal(words(apply(page)), "Apply · 1 Profile · 1 move 40GB · 1 removal 5GB");
  assert.deepEqual(sent(), []);
  await page.click(apply(page));
  const dialog = document.querySelector("[role=dialog]") as HTMLElement;
  assert.deepEqual(
    [...dialog.querySelectorAll("h3")].map(words),
    ["Profiles · 1", "Moves · 1 · 40GB", "Removals · 1 · 5GB"],
  );
  const confirm = dialog.querySelector<HTMLElement>("button.danger") as HTMLElement;
  assert.equal(words(confirm), "Apply and remove 1 Title");
  await page.click(confirm);
  assert.deepEqual(sent(), [
    {
      name: "task_add",
      args: {
        changes: [
          { kind: "profile", title_id: "title_amber", profile_id: "uhd" },
          { kind: "move", title_id: "title_birch", media_path_id: "archive" },
          { kind: "remove", title_id: "title_dusk" },
        ],
      },
    },
  ]);
  // The refused move shows on its row; its mark stays.
  const state = rowOf(page, "Birch Lane").querySelector(".task-word") as HTMLElement;
  // The ? is the word's Help button.
  assert.equal(words(state), "Refused?");
  assert.equal(state.querySelector("button")?.getAttribute("aria-label"), "About Birch Lane");
  assert.equal(cell(page, "Birch Lane", "Media path archive").getAttribute("aria-pressed"), "true");
  // Mutation: `queued` keeps every mark: a second Apply would queue the accepted changes again.
  assert.equal(cell(page, "Amber Coast", "Profile uhd").getAttribute("aria-pressed"), "false");
  assert.equal(cell(page, "Dusk Ward", "Remove").getAttribute("aria-pressed"), "false");
  assert.equal(words(apply(page)), "Apply · 1 move 40GB");
  // Mutation: the refusal ignores the mark: Refused stays after the mark is cleared.
  await page.click(cell(page, "Birch Lane", "Media path archive"));
  assert.equal(rowOf(page, "Birch Lane").querySelector(".task-word"), null);
});

// Mutation: a move's bytes are not taken from the disk it goes to: archive's Free stays.
test("the footer sums each Profile, Media path and disk before and after the marks", async () => {
  const page = await open();
  assert.equal(foot(page, "profile:hd"), "hd 3 115GB");
  assert.equal(foot(page, "used:films"), "films 55GB");
  assert.equal(foot(page, "free:films+shows"), "films + shows 1TB");
  await page.click(cell(page, "Birch Lane", "Media path archive"));
  await page.click(cell(page, "Cedar Hall", "Remove"));
  assert.equal(foot(page, "used:films"), "films 55GB → 15GB");
  assert.equal(foot(page, "used:archive"), "archive 0B → 40GB");
  assert.equal(foot(page, "free:films+shows"), "films + shows 1TB → 1.14TB");
  assert.equal(foot(page, "free:archive"), "archive 2TB → 1.96TB");
  assert.equal(foot(page, "profile:hd"), "hd 3 → 2 115GB → 15GB");
});

// Mutation: the Task's state is not drawn: the cell is empty.
test("a queued Task's state shows on its row", async () => {
  const task = { id: "task_1", change: { kind: "profile", title_id: "title_amber", profile_id: "uhd" }, name: "Amber Coast", files: [], state: "running", reason: null, queued_at: "2026-01-01T00:00:00Z", ended_at: null };
  const page = await open({ task_list: run([{ title_id: "title_amber", tasks: 1, done: 0, failed: 0 }, { title_id: "title_birch", tasks: 1, done: 0, failed: 0 }], task) });
  assert.equal(words(rowOf(page, "Amber Coast").querySelector(".task-word") as HTMLElement), "Running");
  assert.equal(words(rowOf(page, "Birch Lane").querySelector(".task-word") as HTMLElement), "Queued");
});

// #2685. Mutation: `taskSaid` drawing the word of one Task: the count reads Queued.
test("a Title's several Tasks read as one count, done of all", async () => {
  const page = await open({ task_list: run([{ title_id: "title_birch", tasks: 5, done: 2, failed: 0 }], null) });
  assert.equal(words(rowOf(page, "Birch Lane").querySelector(".task-word") as HTMLElement), "2 / 5");
});

const headsOf = (page: Page) => page.findAll((element) => element.matches(".dense-head"))[0];

// Mutation: the ring drawn on the mark and the dot on where the row is now: the classes swap.
test("a marked dot is dot-to and where the row is now is dot-was", async () => {
  const page = await open();
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  assert.match(cell(page, "Amber Coast", "Profile uhd").className, /dot-to/);
  assert.match(cell(page, "Amber Coast", "Profile hd").className, /dot-was/);
});

// Mutation: the bin drawn once for both states: the class and press state do not change.
test("Remove is a grey bin that turns red when marked", async () => {
  const page = await open();
  const remove = cell(page, "Dusk Ward", "Remove");
  assert.equal(remove.querySelector("svg") !== null, true);
  assert.equal(words(remove), "");
  assert.equal(remove.classList.contains("remove-on"), false);
  await page.click(remove);
  assert.equal(cell(page, "Dusk Ward", "Remove").classList.contains("remove-on"), true);
  assert.equal(words(headsOf(page)).includes("Remove"), true);
});

// Mutation: the State or Rating column put back: its head is found.
test("there is no State or Rating column, filter or sort", async () => {
  const page = await open();
  const head = words(headsOf(page));
  assert.doesNotMatch(head, /State|Rating/);
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "Rating").length, 0);
  const sorts = [...(page.find("Sort", "SELECT") as HTMLSelectElement).options].map((option) => option.text);
  assert.equal(sorts.includes("Rating"), false);
});

// Mutation: a done Task is drawn too: the word shows.
test("a failed Task is one word in the title cell, and a done Task says nothing", async () => {
  const titles = [
    { title_id: "title_amber", tasks: 5, done: 4, failed: 1, reason: "no room" },
    { title_id: "title_birch", tasks: 1, done: 1, failed: 0 },
  ];
  const page = await open({ task_list: run(titles, null) });
  const amber = titleOf(page, "Amber Coast");
  assert.equal(words(amber.querySelector(".task-word") as HTMLElement), "Failed?");
  assert.equal(titleOf(page, "Birch Lane").querySelector(".task-word"), null);
});

// Mutation: the Profile and Media path columns share one box: the head holds one box, not two.
test("the Profile columns and the Media path columns each sit in a box that scrolls by itself", async () => {
  const page = await open();
  const boxes = (from: HTMLElement) => [...from.querySelectorAll<HTMLElement>("[data-box]")].map((box) => box.dataset.box);
  assert.deepEqual(boxes(headsOf(page)), ["profile", "mediaPath"]);
  assert.deepEqual(boxes(rowOf(page, "Amber Coast")), ["profile", "mediaPath"]);
  assert.equal(words(headsOf(page)).includes("Kind"), true);
});

// Mutation: the ids kept in the server's order: uhd is first, not hd.
test("the Profile columns follow the Tuner's order", async () => {
  const page = await open();
  const heads = [...headsOf(page).querySelectorAll<HTMLElement>("[data-box=profile] .angled-name")].map(words);
  assert.deepEqual(heads, ["hd", "uhd"]);
});
