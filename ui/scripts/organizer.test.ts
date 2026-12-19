// pnpm test
// #2660: Settings > Organizer marks Titles for a Profile, a move or a removal; nothing is sent before Apply, which
// queues the whole list with task_add and shows each refusal on its row.
import assert from "node:assert/strict";
import { after, beforeEach, test } from "node:test";
import { act, type ComponentType } from "react";
import { calls, done, load, mount, refusal, settle, words, type Answers, type Page } from "./page.ts";

after(done);

const { Organizer } = await load<{ Organizer: ComponentType }>("pages/Organizer.tsx");
const { applyWords } = await load<{ applyWords: (plan: object) => string }>("organizer.ts");

const GB = 1_000_000_000;
const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const IDS = { imdb_id: null, tmdb_id: null, tvdb_id: null };

function row(id: string, name: string, more: { kind?: string; profile?: string; path?: string; gb?: number; res?: string; per?: number } = {}) {
  const { kind = "film", profile = "hd", path = "films", gb = 10, res = "1080p", per = 5 } = more;
  return {
    ...counts,
    title: { id, ids: IDS, kind, name, genre: "Drama", needs_pick: false, never_upgrade: false, profile_id: profile, removed: false, tags: [], year: 2001, rating: 7.1 },
    bytes: gb * GB, downloads: [], held: true, not_found: 0, resolution: res, unchecked: null, upgrading: false, want_state: "available",
    media_path_id: path, added_at: "2026-01-01T00:00:00Z", hdr: "sdr", per_hour: per * GB, target: 4 * GB,
  };
}

const ROWS = [
  row("title_amber", "Amber Coast"),
  row("title_birch", "Birch Lane", { profile: "uhd", gb: 40, res: "2160p", per: 3 }),
  row("title_cedar", "Cedar Hall", { kind: "show", path: "shows", gb: 100, res: "720p", per: 4 }),
  row("title_dusk", "Dusk Ward", { gb: 5 }),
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
    task_list: run([], null),
    ...more,
  };
}

/** `task_add`: a plan answers each removal's `deletes_files` as `deletes` gives it, refused when null; a queue queues nothing. */
const planning = (deletes: boolean | null) => (args: Record<string, unknown>) => {
  if (!args.plan) return { items: [] };
  const removal = (deletes_files: boolean | null) => ({ task_ids: [], refused: deletes_files === null ? "refused" : null, searches: null, deletes_files });
  return { items: (args.changes as { kind: string }[]).map((change) => (change.kind === "title.remove" ? removal(deletes) : { task_ids: [], refused: null, searches: 0, deletes_files: null })) };
};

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
const apply = (page: Page) => page.findAll((element) => element.matches("button.organizer-apply"))[0] as HTMLButtonElement;
const foot = (page: Page, key: string) => words(page.findAll((element) => element.dataset.foot === key)[0]);
const READS = ["title_list", "profile_list", "media_path_list", "task_list"];
/** What was sent to change something: reads and `task_add`'s plans left out. */
const sent = () => calls.filter((call) => !READS.includes(call.name) && !(call.args as { plan?: boolean } | undefined)?.plan);

beforeEach(() => localStorage.clear());

// Mutation: `marked` keeps a mark on a second click (no `all` check): the clear fails.
test("a click marks a Profile, a second click clears it, and nothing is sent", async () => {
  const page = await open();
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
  assert.equal(words(apply(again)), "Apply · 1 removal");
});

// Mutation: `pickRange` adds only the clicked row: two are picked, not three.
test("a click and a Shift-click pick a range, and a key marks every picked row", async () => {
  const page = await open();
  await page.click(titleOf(page, "Amber Coast"));
  await act(async () => titleOf(page, "Cedar Hall").dispatchEvent(new MouseEvent("click", { bubbles: true, shiftKey: true })));
  await settle();
  await page.press(page.findAll((element) => element.matches(".organizer-scroll"))[0], "2");
  assert.match(page.text(), /3\s*picked/);
  for (const name of ["Amber Coast", "Birch Lane", "Cedar Hall"]) {
    assert.equal(rowOf(page, name).classList.contains("organizer-picked"), true, name);
  }
  assert.equal(words(apply(page)), "Apply · 2 Profiles");
});

const shownNames = (page: Page) => page.findAll((element) => element.matches(".organizer-title")).map((element) => words(element).replace(/ 2001.*/, ""));
const select = (page: Page, label: string) => page.find(label, "SELECT") as HTMLSelectElement;

// Mutation: `passes` ignores `kind`: four rows stay.
test("each filter narrows the list and the clear button brings it back", async () => {
  const page = await open();
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "Clear filters").length, 0);
  await page.choose(select(page, "Kind"), "show");
  assert.deepEqual(shownNames(page), ["Cedar Hall"]);
  await page.choose(select(page, "Kind"), "");
  // Mutation: `passes` ignores `profile`.
  await page.choose(select(page, "Profile"), "uhd");
  assert.deepEqual(shownNames(page), ["Birch Lane"]);
  await page.choose(select(page, "Profile"), "");
  // Mutation: `passes` ignores `mediaPath`.
  await page.choose(select(page, "Media path"), "shows");
  assert.deepEqual(shownNames(page), ["Cedar Hall"]);
  await page.choose(select(page, "Media path"), "");
  // Mutation: `passes` reads the target side the other way round.
  await page.choose(select(page, "Target"), "under");
  assert.deepEqual(shownNames(page), ["Birch Lane"]);
  await page.choose(select(page, "Target"), "on");
  assert.deepEqual(shownNames(page), ["Cedar Hall"]);
  await page.choose(select(page, "Target"), "");
  // Mutation: the name filter is case sensitive.
  await page.type(page.find("Name", "INPUT") as HTMLInputElement, "dUSK");
  assert.deepEqual(shownNames(page), ["Dusk Ward"]);
  await page.click(page.find("Clear filters", "BUTTON"));
  assert.equal(shownNames(page).length, 4);
  // Mutation: `passes` ignores `state`.
  await page.click(cell(page, "Amber Coast", "Remove"));
  await page.choose(select(page, "Marked"), "marked");
  assert.deepEqual(shownNames(page), ["Amber Coast"]);
  await page.choose(select(page, "Marked"), "unmarked");
  assert.equal(shownNames(page).length, 3);
  await page.click(page.find("Clear filters", "BUTTON"));
  assert.equal(shownNames(page).length, 4);
});

const headButton = (page: Page, name: string) => page.findAll((element) => element.matches(".organizer-head button.organizer-sort") && words(element).startsWith(name))[0];

// Mutation: `sortBy` keeps the order on a second click: the second read is the first again.
test("a click on a head sorts, a second click turns the order, and another head sorts by itself", async () => {
  const page = await open();
  assert.deepEqual(shownNames(page), ["Amber Coast", "Birch Lane", "Cedar Hall", "Dusk Ward"]);
  await page.click(headButton(page, "Size"));
  assert.deepEqual(shownNames(page), ["Dusk Ward", "Amber Coast", "Birch Lane", "Cedar Hall"]);
  assert.equal(headButton(page, "Size").parentElement?.getAttribute("aria-sort"), "ascending");
  await page.click(headButton(page, "Size"));
  assert.deepEqual(shownNames(page), ["Cedar Hall", "Birch Lane", "Amber Coast", "Dusk Ward"]);
  assert.equal(headButton(page, "Size").parentElement?.getAttribute("aria-sort"), "descending");
  // Mutation: the Res key sorts the text: 2160p reads before 720p.
  await page.click(headButton(page, "Res"));
  assert.deepEqual(shownNames(page), ["Cedar Hall", "Amber Coast", "Dusk Ward", "Birch Lane"]);
  assert.equal(headButton(page, "Size").parentElement?.getAttribute("aria-sort"), null);
  await page.click(headButton(page, "Target"));
  assert.deepEqual(shownNames(page), ["Birch Lane", "Cedar Hall", "Amber Coast", "Dusk Ward"]);
  await page.click(headButton(page, "Title"));
  assert.deepEqual(shownNames(page), ["Amber Coast", "Birch Lane", "Cedar Hall", "Dusk Ward"]);
  await page.click(headButton(page, "Title"));
  assert.deepEqual(shownNames(page), ["Dusk Ward", "Cedar Hall", "Birch Lane", "Amber Coast"]);
});

// Mutation: Pick all picks the rows of the whole library, not the shown ones: the count reads 4.
test("the head row counts the shown and picked rows, Pick all picks the shown, Unpick clears", async () => {
  const page = await open();
  const head = headsOf(page).querySelector(".organizer-title-head") as HTMLElement;
  const counts = () => [...head.querySelectorAll(".organizer-count")].map(words);
  assert.deepEqual(counts(), ["4 shown", "0 picked"]);
  assert.equal((page.find("Unpick", "BUTTON") as HTMLButtonElement).disabled, true);
  await page.choose(select(page, "Kind"), "film");
  await page.click(page.find("Pick all", "BUTTON"));
  assert.deepEqual(counts(), ["3 shown", "3 picked"]);
  assert.equal(rowOf(page, "Dusk Ward").classList.contains("organizer-picked"), true);
  await page.click(page.find("Unpick", "BUTTON"));
  assert.deepEqual(counts(), ["3 shown", "0 picked"]);
  assert.equal(page.findAll((element) => element.matches(".organizer-picked")).length, 0);
  assert.equal(head.querySelector("button[aria-label='About Keys']") !== null, true);
});

// Mutation: `changesOf` puts removals first: the order differs.
test("Apply lists the three groups, the confirmation covers the removals, and one task_add carries them in order", async () => {
  const queued = { items: [{ task_ids: ["task_1"], refused: null }, { task_ids: [], refused: "no room on archive" }, { task_ids: ["task_3"], refused: null }] };
  const planned = { items: [{ task_ids: [], refused: null, searches: 1, deletes_files: null }, { task_ids: [], refused: null, searches: null, deletes_files: false }] };
  const page = await open({ task_add: (args) => (args.plan ? planned : queued) });
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  await page.click(cell(page, "Birch Lane", "Media path archive"));
  await page.click(cell(page, "Dusk Ward", "Remove"));
  assert.equal(words(apply(page)), "Apply · 1 Profile · 1 move · 1 removal");
  assert.deepEqual(sent(), []);
  await page.click(apply(page));
  const dialog = document.querySelector("[role=dialog]") as HTMLElement;
  assert.deepEqual(
    [...dialog.querySelectorAll("h3")].map(words),
    ["Profiles · 1 · 1 search", "Moves · 1 · 40GB", "Removals · 1 · files stay on disk"],
  );
  const confirm = dialog.querySelector<HTMLElement>("button.danger") as HTMLElement;
  assert.equal(words(confirm), "Apply and remove 1 Title");
  await page.click(confirm);
  assert.deepEqual(sent(), [
    {
      name: "task_add",
      args: {
        changes: [
          { kind: "title.set_profile", title_id: "title_amber", profile_id: "uhd" },
          { kind: "file.move", title_id: "title_birch", media_path_id: "archive" },
          { kind: "title.remove", title_id: "title_dusk" },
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
  assert.equal(words(apply(page)), "Apply · 1 move");
  // Mutation: the refusal ignores the mark: Refused stays after the mark is cleared.
  await page.click(cell(page, "Birch Lane", "Media path archive"));
  assert.equal(rowOf(page, "Birch Lane").querySelector(".task-word"), null);
});

const dialogOf = () => document.querySelector("[role=dialog]") as HTMLElement;
const groupHeads = () => [...dialogOf().querySelectorAll("h3")].map(words);
const buttonsOf = () => [...dialogOf().querySelectorAll(".apply-actions button")].map(words);

// #2742. Mutation: `deletes` true for any plan answered: the head reads Deletes 5GB.
test("a removal whose plan keeps its files reads files stay on disk and lists no size", async () => {
  const page = await open({ task_add: planning(false) });
  await page.click(cell(page, "Dusk Ward", "Remove"));
  await page.click(apply(page));
  assert.deepEqual(groupHeads(), ["Removals · 1 · files stay on disk"]);
  assert.equal(words(dialogOf().querySelector("li") as HTMLElement), "Dusk Ward 2001");
});

// #2742. Mutation: `deletes` false for any plan answered: the head reads files stay on disk.
test("a removal whose plan deletes its files reads Deletes with the size, and no setting is read", async () => {
  const page = await open({ task_add: planning(true) });
  await page.click(cell(page, "Dusk Ward", "Remove"));
  await page.click(apply(page));
  assert.deepEqual(groupHeads(), ["Removals · 1 · Deletes 5GB"]);
  assert.equal(words(dialogOf().querySelector("li") as HTMLElement), "Dusk Ward 20015GB");
  assert.deepEqual(calls.filter((call) => call.name === "settings_get"), []);
});

// #2742. Mutation: a refused plan's missing `deletes_files` read as false: the head reads files stay on disk.
test("a removal whose plan is refused says nothing of its files", async () => {
  const page = await open({ task_add: planning(null) });
  await page.click(cell(page, "Dusk Ward", "Remove"));
  await page.click(apply(page));
  assert.deepEqual(groupHeads(), ["Removals · 1"]);
});

// Mutation: the Removals group draws with no removals: a head appears.
test("with no removals marked, the dialog shows neither, and closes with Cancel keeping the marks", async () => {
  const page = await open();
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  await page.click(apply(page));
  assert.deepEqual(groupHeads(), ["Profiles · 1"]);
  assert.doesNotMatch(words(dialogOf()), /stay on disk|Deletes/);
  assert.deepEqual(buttonsOf(), ["Apply", "Cancel"]);
  await page.click(dialogOf().querySelectorAll<HTMLElement>(".apply-actions button")[1]);
  assert.equal(document.querySelector("[role=dialog]"), null);
  assert.equal(cell(page, "Amber Coast", "Profile uhd").getAttribute("aria-pressed"), "true");
  assert.deepEqual(sent(), []);
});

// Mutation: the removal branch says Cancel too: the Keep line fails.
test("with a removal marked, the buttons read the confirm's words", async () => {
  const page = await open();
  await page.click(cell(page, "Dusk Ward", "Remove"));
  await page.click(apply(page));
  assert.deepEqual(buttonsOf(), ["Apply and remove 1 Title", "Keep"]);
});

const removeButton = () => dialogOf().querySelector<HTMLButtonElement>(".apply-actions button.danger") as HTMLButtonElement;

// #2744. Mutation: `refused={!planned}` dropped: the button is live before the plan says whether files go.
test("a removal cannot be confirmed before the plan answers, and can once it has", async () => {
  let answer: (() => void) | undefined;
  const page = await open({
    task_add: (args) => (args.plan ? new Promise((resolve) => (answer = () => resolve(planning(true)(args)))) : { items: [] }),
  });
  await page.click(cell(page, "Dusk Ward", "Remove"));
  await page.click(apply(page));
  assert.equal(removeButton().disabled, true);
  await act(async () => answer?.());
  await settle();
  assert.equal(removeButton().disabled, false);
});

// #2744. Mutation: the plan's failure swallowed: no error shows and the dialog waits for good.
test("a failed plan shows its error and the removal stays unconfirmable", async () => {
  const page = await open({ task_add: () => refusal("internal", "plan broke", 500) });
  await page.click(cell(page, "Dusk Ward", "Remove"));
  await page.click(apply(page));
  assert.notEqual(dialogOf().querySelector(".error-box"), null);
  assert.equal(removeButton().disabled, true);
});

// #2736. Mutation: the count taken from the marks, not the plan: "2 searches".
test("the Profiles group counts the searches the server's plan says the changes start", async () => {
  const planned = { items: [{ task_ids: [], refused: null, searches: 3 }, { task_ids: [], refused: null, searches: 0 }] };
  const page = await open({ task_add: (args) => (args.plan ? planned : { items: [] }) });
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  await page.click(cell(page, "Dusk Ward", "Profile uhd"));
  await page.click(cell(page, "Birch Lane", "Media path archive"));
  await page.click(apply(page));
  const dialog = document.querySelector("[role=dialog]") as HTMLElement;
  assert.equal(words(dialog.querySelector("h3") as HTMLElement), "Profiles · 2 · 3 searches");
  const plans = calls.filter((call) => call.name === "task_add").map((call) => call.args);
  assert.deepEqual(plans, [
    {
      changes: [
        { kind: "title.set_profile", title_id: "title_amber", profile_id: "uhd" },
        { kind: "title.set_profile", title_id: "title_dusk", profile_id: "uhd" },
      ],
      plan: true,
    },
  ]);
});

// Mutation: a removed row still counts in the Profile it had: hd stays at 3.
test("the footer sums each Profile before and after the marks, and says nothing of Media paths or disks", async () => {
  const page = await open();
  assert.equal(foot(page, "profile:hd"), "hd 3 115GB");
  await page.click(cell(page, "Cedar Hall", "Remove"));
  assert.equal(foot(page, "profile:hd"), "hd 3 → 2 115GB → 15GB");
  const line = words(page.findAll((element) => element.matches(".organizer-foot"))[0]);
  assert.doesNotMatch(line, /Used|Free/);
});

// Mutation: the Task's state is not drawn: the cell is empty.
test("a queued Task's state shows on its row", async () => {
  const task = { id: "task_1", change: { kind: "title.set_profile", title_id: "title_amber", profile_id: "uhd" }, name: "Amber Coast", files: [], state: "running", reason: null, queued_at: "2026-01-01T00:00:00Z", ended_at: null };
  const page = await open({ task_list: run([{ title_id: "title_amber", tasks: 1, done: 0, failed: 0 }, { title_id: "title_birch", tasks: 1, done: 0, failed: 0 }], task) });
  assert.equal(words(rowOf(page, "Amber Coast").querySelector(".task-word") as HTMLElement), "Running");
  assert.equal(words(rowOf(page, "Birch Lane").querySelector(".task-word") as HTMLElement), "Queued");
});

// #2685. Mutation: `taskSaid` drawing the word of one Task: the count reads Queued.
test("a Title's several Tasks read as one count, done of all", async () => {
  const page = await open({ task_list: run([{ title_id: "title_birch", tasks: 5, done: 2, failed: 0 }], null) });
  assert.equal(words(rowOf(page, "Birch Lane").querySelector(".task-word") as HTMLElement), "2 / 5");
});

const headsOf = (page: Page) => page.findAll((element) => element.matches(".organizer-head"))[0];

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

// Mutation: the Rating column, a title, or the removed filters put back: each is found.
test("the page draws no title, no State or Rating column and none of the removed filters or sorts", async () => {
  const page = await open();
  const head = words(headsOf(page));
  assert.doesNotMatch(head, /State|Rating/);
  // The one h1 names the browser tab and is drawn for no one else.
  assert.deepEqual(page.findAll((element) => element.matches("h1, h2")).map((element) => [element.tagName, element.className]), [["H1", "visually-hidden"]]);
  for (const label of ["Genre", "Year", "Size", "Resolution", "HDR", "Added", "Sort", "Rating"]) {
    assert.equal(page.findAll((element) => element.getAttribute("aria-label") === label).length, 0, label);
  }
  assert.deepEqual(
    page.findAll((element) => element.matches(".organizer-bar select")).map((element) => element.getAttribute("aria-label")),
    ["Kind", "Profile", "Media path", "Target", "Marked"],
  );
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

// Mutation: `applyWords` adds `sizeLabel(...)` after the move count: the words carry a size.
test("Apply's words hold counts only, so the toolbar line is never cut", () => {
  const many = (n: number) => Array.from({ length: n }, (_, i) => ({ row: ROWS[i % ROWS.length], to: "films" }));
  const plan = { profiles: many(120), moves: many(250), removals: many(111).map(({ row }) => row) };
  assert.equal(applyWords(plan), "120 Profiles · 250 moves · 111 removals");
});
