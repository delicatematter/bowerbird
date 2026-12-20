// pnpm test
// #2660, #2758: the Library's Organize mode marks Titles for a Profile, Locked, a move or a removal; nothing is sent
// before Apply, which queues the whole list with task_add and shows each refusal on its row.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, type ComponentType } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
import { calls, done, load, mount, refusal, settle, stepped, words, type Answers, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { applyWords } = await load<{ applyWords: (plan: object) => string }>("organizer.ts");
const { navigate } = await load<{ navigate: (to: string) => void }>("router.tsx");

const GB = 1_000_000_000;
const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const IDS = { imdb_id: null, tmdb_id: null, tvdb_id: null };

/** `added`: the month its first file came, so the default sort, Recently added, reads Amber Coast first. */
function row(id: string, name: string, more: { kind?: string; profile?: string; path?: string; gb?: number; res?: string; per?: number; locked?: boolean; added?: number } = {}) {
  const { kind = "film", profile = "hd", path = "films", gb = 10, res = "1080p", per = 5, locked = false, added = 1 } = more;
  return {
    ...counts,
    title: { id, ids: IDS, kind, name, genre: "Drama", needs_pick: false, locked, profile_id: profile, removed: false, tags: [], year: 2001, rating: 7.1 },
    bytes: gb * GB, downloads: [], held: true, not_found: 0, resolution: res, unchecked: null, upgrading: false, want_state: "available",
    media_path_id: path, added_at: `2026-0${added}-01T00:00:00Z`, hdr: "sdr", per_hour: per * GB, target: 4 * GB, findings: [] as object[],
  };
}

const ROWS = [
  row("title_amber", "Amber Coast", { added: 4 }),
  row("title_birch", "Birch Lane", { profile: "uhd", gb: 40, res: "2160p", per: 3, added: 3 }),
  row("title_cedar", "Cedar Hall", { kind: "show", path: "shows", gb: 100, res: "720p", per: 4, added: 2 }),
  row("title_dusk", "Dusk Ward", { gb: 5, locked: true }),
];

const mediaPath = (id: string, free: string) => ({
  covered_by: [], default_for: [], effective_methods: [], free, held: { bytes: 0, files: 0, titles: 0 }, media_path_id: id,
  path: `/srv/${id}`, placement: [], remove_refused: [], scanning: false, storage: {}, takes_untagged: [], total: "4TB",
});

/** `title_list` as the server narrows and sorts: by kind, Profile and Locked, largest first for `size`. */
function listed(args: Record<string, unknown>) {
  const kinds = (args.kinds as string[] | undefined) ?? [];
  const items = ROWS.filter(
    (r) => (kinds.length === 0 || kinds.includes(r.title.kind)) && (!args.profile_id || r.title.profile_id === args.profile_id) && (!args.locked || r.title.locked),
  );
  if (args.sort === "size") items.sort((a, b) => b.bytes - a.bytes);
  const limit = Number(args.limit ?? 60);
  return { items: items.slice(0, limit), total: items.length, next_offset: null, all: ROWS.length, media_paths: [] };
}

/** `settings_get` with `engine.delete_removed_files` as given. */
const settings = (deleting: boolean) => ({ fields: [], origins: {}, restarting: false, values: { engine: { delete_removed_files: deleting } } });

function answers(more: Answers = {}): Answers {
  return {
    title_list: listed,
    profile_list: {
      new_want_profile_id: "hd", remove_refused: {}, titles: {},
      profiles: ["uhd", "hd"].map((id) => ({ id, tolerance: "10%", levels: [], item: { levels: [] }, choose_after: "1h", description: null, origin: "builtin" })),
    },
    // films and shows share one disk: the same free bytes.
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, tags: [], media_paths: [mediaPath("films", "1TB"), mediaPath("shows", "1TB"), mediaPath("archive", "2TB")] },
    task_list: run([], null),
    onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
    library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
    warning_list: { items: [], total: 0, next_offset: null },
    settings_get: settings(false),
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

const open = (more?: Answers, address = "/?organize") => mount(Library, address, answers(more));
const titleOf = (page: Page, name: string) =>
  page.findAll((element) => element.matches(".organizer-title") && words(element).startsWith(name))[0];
const rowOf = (page: Page, name: string) => titleOf(page, name).closest("[data-row]") as HTMLElement;
const cell = (page: Page, name: string, label: string) => rowOf(page, name).querySelector<HTMLElement>(`[aria-label="${label}"]`) as HTMLElement;
const apply = (page: Page) => page.findAll((element) => element.matches("button.organizer-apply"))[0] as HTMLButtonElement;
const foot = (page: Page, key: string) => words(page.findAll((element) => element.dataset.foot === key)[0]);
const feet = (page: Page) => page.findAll((element) => element.dataset.foot !== undefined).map((element) => element.dataset.foot);
const organize = (page: Page) => page.find<HTMLButtonElement>("Organize", "BUTTON");
/** What was sent to change something: reads and `task_add`'s plans left out. */
const sent = () => calls.filter((call) => /_(add|set|remove|move|scan)$/.test(call.name) && !(call.args as { plan?: boolean } | undefined)?.plan);
const shownNames = (page: Page) => page.findAll((element) => element.matches(".organizer-title")).map((element) => words(element).replace(/ 2001.*/, ""));
const cardNames = (page: Page) => page.findAll((element) => element.className === "card-name").map(words);
/** A filter's select, the Filters row opened first when it is shut. */
async function select(page: Page, label: string): Promise<HTMLSelectElement> {
  const filters = page.find<HTMLButtonElement>("Filters", "BUTTON");
  if (filters.getAttribute("aria-expanded") === "false") await page.click(filters);
  return page.find(label, "SELECT") as HTMLSelectElement;
}

// Mutation: `marked` keeps a mark on a second click (no `all` check): the clear fails.
test("a click marks a Profile, a second click clears it, and nothing is sent", async () => {
  const page = await open();
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  assert.equal(cell(page, "Amber Coast", "Profile uhd").getAttribute("aria-pressed"), "true");
  assert.equal(words(apply(page)), "Apply · 1 Profile");
  assert.equal(foot(page, "profile:uhd"), "uhd 1 → 2");
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  assert.equal(apply(page).disabled, true);
  assert.deepEqual(sent(), []);
});

// #2795. Mutation: the effect that drops the marks removed: the mark and the Apply words are still there.
test("turning Organize off drops every unapplied mark, and the next entry starts clean", async () => {
  const page = await open();
  await page.click(cell(page, "Dusk Ward", "Remove"));
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  assert.equal(words(apply(page)), "Apply · 1 Profile · 1 removal");
  await page.click(organize(page));
  assert.equal(page.address(), "/");
  assert.deepEqual(cardNames(page).length, 4);
  await page.click(organize(page));
  assert.equal(page.address(), "/?organize");
  assert.equal(cell(page, "Dusk Ward", "Remove").getAttribute("aria-pressed"), "false");
  assert.equal(apply(page).disabled, true);
  assert.equal(words(apply(page)), "Apply");
  assert.deepEqual(feet(page), []);
  assert.deepEqual(sent(), []);
});

// #2758. Mutation: `useLeaveGuard` given false: the page leaves at once.
test("leaving the page with marks asks first", async () => {
  const page = await open();
  await page.click(cell(page, "Dusk Ward", "Remove"));
  await act(async () => navigate("/wants"));
  await settle();
  assert.match(words(document.querySelector("[role=dialog]") as HTMLElement), /Leave without saving\?/);
  assert.equal(page.address(), "/?organize");
});

// #2758. Mutation: the Organizer listing `{ held: true }` for its rows, not the Library's ask: four rows show.
test("a Library filter set before Organize narrows its rows, and the cards again once it is off", async () => {
  const page = await open({}, "/?kind=show");
  assert.deepEqual(cardNames(page), ["Cedar Hall"]);
  await page.click(organize(page));
  assert.deepEqual(shownNames(page), ["Cedar Hall"]);
  await page.choose(await select(page, "Kind"), "film");
  assert.deepEqual(shownNames(page), ["Amber Coast", "Birch Lane", "Dusk Ward"]);
  await page.click(organize(page));
  assert.deepEqual(cardNames(page), ["Amber Coast", "Birch Lane", "Dusk Ward"]);
  assert.equal(page.address(), "/?kind=film");
});

// #2758. Mutation: the rows sorted by name in the page: Amber Coast is first.
test("the rows follow the Library's sort", async () => {
  const page = await open({}, "/?sort=size&organize");
  assert.deepEqual(shownNames(page), ["Cedar Hall", "Birch Lane", "Amber Coast", "Dusk Ward"]);
});

// #2758. Mutation: the plan read from the shown rows: the hidden row's mark is not sent.
test("a mark on a row a filter then hides still counts in Apply and the footer", async () => {
  const page = await open();
  await page.click(cell(page, "Cedar Hall", "Profile uhd"));
  await page.choose(await select(page, "Kind"), "film");
  assert.equal(titleOf(page, "Cedar Hall"), undefined);
  assert.equal(words(apply(page)), "Apply · 1 Profile");
  assert.equal(foot(page, "profile:uhd"), "uhd 1 → 2");
});

// Mutation: `pickRange` adds only the clicked row: two are picked, not three.
test("a click and a Shift-click pick a range, and a click on a column marks every picked row", async () => {
  const page = await open();
  await page.click(titleOf(page, "Amber Coast"));
  await act(async () => titleOf(page, "Cedar Hall").dispatchEvent(new MouseEvent("click", { bubbles: true, shiftKey: true })));
  await settle();
  assert.match(page.text(), /3\s*picked/);
  for (const name of ["Amber Coast", "Birch Lane", "Cedar Hall"]) {
    assert.equal(rowOf(page, name).classList.contains("organizer-picked"), true, name);
  }
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  assert.equal(words(apply(page)), "Apply · 2 Profiles");
});

// #2795. Mutation: the digit, L and X keys restored in the key handler: a mark appears.
test("no key press marks a row, and no header holds a key hint", async () => {
  const page = await open();
  const scroll = page.findAll((element) => element.matches(".organizer-scroll"))[0];
  await page.click(titleOf(page, "Amber Coast"));
  for (const key of ["1", "2", "l", "L", "x", "X", "0", "Delete"]) await page.press(scroll, key);
  assert.equal(apply(page).disabled, true);
  assert.equal(page.findAll((element) => element.matches(".organizer-row .dot-to, .organizer-row .remove-on")).length, 0);
  assert.equal(headsOf(page).querySelector("kbd"), null);
});

// Mutation: Pick all picks the rows of the whole library, not the shown ones: the count reads 4.
test("the head row counts the shown and picked rows, Pick all picks the shown, Unpick clears", async () => {
  const page = await open();
  const head = headsOf(page).querySelector(".organizer-title-head") as HTMLElement;
  const counts = () => [...headsOf(page).querySelectorAll(".organizer-title-head .organizer-count")].map(words);
  assert.deepEqual(counts(), ["4 shown", "0 picked"]);
  assert.equal((page.find("Unpick", "BUTTON") as HTMLButtonElement).disabled, true);
  await page.choose(await select(page, "Kind"), "film");
  await page.click(page.find("Pick all", "BUTTON"));
  assert.deepEqual(counts(), ["3 shown", "3 picked"]);
  assert.equal(rowOf(page, "Dusk Ward").classList.contains("organizer-picked"), true);
  await page.click(page.find("Unpick", "BUTTON"));
  assert.deepEqual(counts(), ["3 shown", "0 picked"]);
  assert.equal(page.findAll((element) => element.matches(".organizer-picked")).length, 0);
  assert.equal(head.querySelector("button[aria-label='About Keys']") !== null, true);
});

// Mutation: `changesOf` puts removals first: the order differs.
test("Apply lists the groups, the confirmation covers the removals, and one task_add carries them in order", async () => {
  const queued = { items: [{ task_ids: ["task_1"], refused: null }, { task_ids: [], refused: "no room on archive" }, { task_ids: ["task_3"], refused: null }] };
  const planned = { items: [{ task_ids: [], refused: null, searches: 1, deletes_files: null }, { task_ids: [], refused: null, searches: null, deletes_files: null }, { task_ids: [], refused: null, searches: null, deletes_files: false }] };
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
test("a removal whose plan deletes its files reads Deletes with the size, whatever the setting says", async () => {
  const page = await open({ task_add: planning(true) });
  await page.click(cell(page, "Dusk Ward", "Remove"));
  await page.click(apply(page));
  assert.deepEqual(groupHeads(), ["Removals · 1 · Deletes 5GB"]);
  assert.equal(words(dialogOf().querySelector("li") as HTMLElement), "Dusk Ward 20015GB");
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
  const planned = { items: [{ task_ids: [], refused: null, searches: 3 }, { task_ids: [], refused: null, searches: 0 }, { task_ids: [], refused: null, searches: null }] };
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
        { kind: "file.move", title_id: "title_birch", media_path_id: "archive" },
      ],
      plan: true,
    },
  ]);
});

// Mutation: a removed row still counts in the Profile it had: hd stays at 3.

// #2758. Mutation: `footerOf` listing every Profile: uhd shows unchanged.
test("the footer lists only the Profiles whose count changes, with the count after Apply and no size", async () => {
  const page = await open();
  assert.deepEqual(feet(page), []);
  assert.equal(page.findAll((element) => element.matches(".organizer-foot")).length, 0);
  // Mutation: a removed row still counts in the Profile it had: hd stays at 3.
  await page.click(cell(page, "Cedar Hall", "Remove"));
  assert.equal(foot(page, "profile:hd"), "hd 3 → 2");
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  assert.deepEqual(feet(page).filter((key) => key?.startsWith("profile")), ["profile:hd", "profile:uhd"]);
  assert.equal(foot(page, "profile:uhd"), "uhd 1 → 2");
});

// #2795. Mutation: `Used` counting every Media path: films shows unchanged; or a size after a Profile: the words differ.
test("Used shows the size change per Media path after the Profiles, on the one line, in red", async () => {
  const page = await open({ settings_get: settings(true) });
  await page.click(cell(page, "Cedar Hall", "Delete"));
  await page.click(cell(page, "Birch Lane", "Media path archive"));
  assert.deepEqual(feet(page), ["profile:hd", "used:films", "used:shows", "used:archive"]);
  assert.equal(foot(page, "used:shows"), "shows 100GB → 0B");
  assert.equal(foot(page, "used:films"), "films 55GB → 15GB");
  assert.equal(foot(page, "used:archive"), "archive 0B → 40GB");
  assert.equal(page.findAll((element) => element.matches(".organizer-foot")).length, 1);
  const line = words(page.findAll((element) => element.matches(".organizer-foot"))[0]);
  assert.match(line, /^Profilehd 3 → 2Usedfilms 55GB → 15GBshows /);
  for (const key of ["used:shows", "profile:hd"]) {
    const after = page.findAll((element) => element.dataset.foot === key)[0].querySelector(".organizer-after");
    assert.equal(after?.className, "organizer-after");
  }
});

// #2799. Mutation: a removal leaving its Media path's Used with engine.delete_removed_files off: used:shows shows.
test("with deleting off a removal changes its Profile count and no Used", async () => {
  const page = await open();
  await page.click(cell(page, "Cedar Hall", "Remove"));
  assert.deepEqual(feet(page), ["profile:hd"]);
  assert.doesNotMatch(words(page.findAll((element) => element.matches(".organizer-foot"))[0]), /Used/);
});

// #2795. Mutation: the Media path sums kept apart from marks: moving a Title leaves Used empty.
test("a footer with only a move shows Used and no Profile group", async () => {
  const page = await open();
  await page.click(cell(page, "Amber Coast", "Media path archive"));
  assert.deepEqual(feet(page), ["used:films", "used:archive"]);
  assert.doesNotMatch(words(page.findAll((element) => element.matches(".organizer-foot"))[0]), /Profile/);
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


// #2758. Mutation: the Organizer's own filter line put back: its Target and Marked selects are found.
test("Organize draws the Library's one set of filters, no filter line of its own, and no State or Rating column", async () => {
  const page = await open();
  const head = words(headsOf(page));
  assert.doesNotMatch(head, /State|Rating/);
  await select(page, "Kind");
  const selects = page.findAll((element) => element.tagName === "SELECT").map((element) => element.getAttribute("aria-label"));
  assert.deepEqual(selects, ["Sort", "Kind", "State", "Quality held", "Profile"]);
  assert.equal(page.findAll((element) => element.matches(".organizer-sort, [aria-sort]")).length, 0);
  // Unmark all and Apply at the toolbar's right end.
  const end = page.findAll((element) => element.matches(".toolbar .toolbar-end"))[0];
  assert.deepEqual([...end.children].map(words), ["Run Doctor", "Unmark all", "Apply"]);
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
  const heads = page.findAll((element) => element.matches(".organizer-band [data-box=profile] .upright-name")).map(words);
  assert.deepEqual(heads, ["hd", "uhd"]);
});

// Mutation: `applyWords` adds `sizeLabel(...)` after the move count: the words carry a size.
test("Apply's words hold counts only, so the toolbar line is never cut", () => {
  const many = (n: number) => Array.from({ length: n }, (_, i) => ({ row: ROWS[i % ROWS.length], to: "films" }));
  const locks = [...many(3).map(({ row }) => ({ row, to: true })), ...many(2).map(({ row }) => ({ row, to: false }))];
  const plan = { profiles: many(120), locks, moves: many(250), removals: many(111).map(({ row }) => row), replaces: [], ignores: [] };
  assert.equal(applyWords(plan), "120 Profiles · 3 locks · 2 unlocks · 250 moves · 111 removals");
});

const locked = (page: Page, name: string) => cell(page, name, "Locked");

// #2757. Mutation: `lockMarked` marking the row's own Locked: Dusk Ward's click marks nothing.
test("the Locked circle marks a row to be Locked or not, a second click clears it, and nothing is sent", async () => {
  const page = await open();
  assert.match(locked(page, "Dusk Ward").className, /dot-now/);
  assert.equal(locked(page, "Amber Coast").className, "dot");
  await page.click(locked(page, "Amber Coast"));
  assert.match(locked(page, "Amber Coast").className, /dot-to/);
  assert.equal(locked(page, "Amber Coast").getAttribute("aria-pressed"), "true");
  await page.click(locked(page, "Dusk Ward"));
  assert.match(locked(page, "Dusk Ward").className, /dot-was/);
  assert.equal(locked(page, "Dusk Ward").getAttribute("aria-pressed"), "false");
  assert.equal(words(apply(page)), "Apply · 1 lock · 1 unlock");
  await page.click(locked(page, "Dusk Ward"));
  assert.match(locked(page, "Dusk Ward").className, /dot-now/);
  assert.equal(words(apply(page)), "Apply · 1 lock");
  assert.deepEqual(sent(), []);
});

// #2757. Mutation: the click marking only the clicked row: one lock, not three.
test("a click on Locked marks every picked row, and a second click makes them the opposite", async () => {
  const page = await open();
  await page.click(page.find("Pick all", "BUTTON"));
  await page.click(locked(page, "Amber Coast"));
  // Dusk Ward is Locked already: only the other three are marked.
  assert.equal(words(apply(page)), "Apply · 3 locks");
  // The clicked row is now to be Locked, so a second click makes every picked row not Locked: Dusk Ward too.
  await page.click(locked(page, "Amber Coast"));
  assert.equal(words(apply(page)), "Apply · 1 unlock");
});

// #2757. Mutation: `changesOf` leaving the Locked marks out: no title.set_locked is sent.
test("Apply lists the Locked changes with the searches the plan says, and queues one title.set_locked per Title", async () => {
  const plans = (args: Record<string, unknown>) =>
    args.plan
      ? { items: (args.changes as { kind: string; locked?: boolean }[]).map((change) => ({ task_ids: [], refused: null, searches: change.locked === false ? 3 : 0, deletes_files: null })) }
      : { items: (args.changes as object[]).map((_, i) => ({ task_ids: [`task_${i}`], refused: null })) };
  const page = await open({ task_add: plans });
  await page.click(locked(page, "Amber Coast"));
  await page.click(locked(page, "Dusk Ward"));
  await page.click(apply(page));
  assert.deepEqual(groupHeads(), ["Locked · 2 · 3 searches"]);
  assert.deepEqual([...dialogOf().querySelectorAll("li")].map(words), ["Amber Coast 2001Lock", "Dusk Ward 2001Unlock"]);
  await page.click(dialogOf().querySelector<HTMLElement>(".apply-actions button.primary") as HTMLElement);
  assert.deepEqual(sent(), [
    {
      name: "task_add",
      args: {
        changes: [
          { kind: "title.set_locked", title_id: "title_amber", locked: true },
          { kind: "title.set_locked", title_id: "title_dusk", locked: false },
        ],
      },
    },
  ]);
  assert.equal(apply(page).disabled, true);
});


// #2774. Mutation: the plan sent without the moves (`moves: []`): no refusal reaches the list.
test("a move the plan refuses is named under its line before Apply, and a move it accepts is not", async () => {
  const taken = "Taken: Media path archive already holds Birch Lane (2001)";
  const plans = (args: Record<string, unknown>) =>
    args.plan
      ? { items: (args.changes as { title_id: string }[]).map((change) => ({ task_ids: [], refused: change.title_id === "title_birch" ? taken : null, searches: null, deletes_files: null })) }
      : { items: [] };
  const page = await open({ task_add: plans });
  await page.click(cell(page, "Birch Lane", "Media path archive"));
  await page.click(cell(page, "Amber Coast", "Media path archive"));
  await page.click(apply(page));
  const lines = [...dialogOf().querySelectorAll("li")];
  assert.deepEqual(lines.map(words), [`Amber Coast 2001films → archive · 10GB`, `Birch Lane 2001films → archive · 40GB${taken}`]);
  assert.deepEqual([...dialogOf().querySelectorAll(".apply-refused")].map((element) => element.closest("li")?.querySelector("span")?.textContent?.slice(0, 5)), ["Birch"]);
  assert.equal(dialogOf().querySelector<HTMLButtonElement>(".apply-actions button.primary")?.disabled, false);
  assert.deepEqual(sent(), []);
});

// Mutation: `Apply` leaves the refused move's mark out of the list it sends, or clears it.
test("Apply with one refused move and one good one sends both, and the refused row reads Refused after", async () => {
  const answer = (args: Record<string, unknown>) =>
    args.plan
      ? { items: [{ task_ids: [], refused: null, searches: null, deletes_files: null }, { task_ids: [], refused: "Taken", searches: null, deletes_files: null }] }
      : { items: [{ task_ids: ["task_1"], refused: null }, { task_ids: [], refused: "Taken" }] };
  const page = await open({ task_add: answer });
  await page.click(cell(page, "Amber Coast", "Media path archive"));
  await page.click(cell(page, "Birch Lane", "Media path archive"));
  await page.click(apply(page));
  await page.click(dialogOf().querySelector<HTMLElement>(".apply-actions button.primary") as HTMLElement);
  assert.deepEqual((sent()[0]?.args as { changes: { title_id: string }[] }).changes.map((change) => change.title_id), ["title_amber", "title_birch"]);
  assert.equal(words(rowOf(page, "Birch Lane").querySelector(".task-word") as HTMLElement), "Refused?");
  assert.equal(cell(page, "Amber Coast", "Media path archive").getAttribute("aria-pressed"), "false");
  assert.equal(cell(page, "Birch Lane", "Media path archive").getAttribute("aria-pressed"), "true");
});

// Mutation: `.apply-actions` without its `gap`: the buttons touch.
test("the Apply dialog's two buttons have a gap between them", { skip: noChrome }, async () => {
  const page = await open();
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  await page.click(apply(page));
  const actions = (dialogOf().querySelector(".apply-actions") as HTMLElement).outerHTML;
  const gap = await measure<number>(
    actions,
    680,
    `(() => { const [a, b] = document.querySelectorAll(".apply-actions button"); return Math.round(b.getBoundingClientRect().left - a.getBoundingClientRect().right); })()`,
  );
  assert.ok(gap >= 4, `the buttons sit ${gap}px apart`);
});

// #2776. Mutation: the mark drawn for every card, or for none.
test("a card of a Locked Title shows Locked and one of an unlocked Title does not", async () => {
  const page = await open(undefined, "/");
  const card = (name: string) => page.findAll((element) => element.matches("a.card") && words(element).includes(name))[0];
  assert.match(words(card("Dusk Ward")), /Locked/);
  assert.doesNotMatch(words(card("Amber Coast")), /Locked/);
});

// #2794. Mutation: `aria-pressed` reading the opposite: the button reads pressed while off.
test("Organize is a button beside Scan, pressed while on", async () => {
  const page = await open(undefined, "/");
  const head = page.findAll((element) => element.matches(".page-head .head-actions"))[0];
  assert.deepEqual([...head.querySelectorAll("button")].map(words).slice(-2), ["Scan", "Organize"]);
  assert.equal(organize(page).getAttribute("aria-pressed"), "false");
  await page.click(organize(page));
  assert.equal(organize(page).getAttribute("aria-pressed"), "true");
  assert.equal(page.address(), "/?organize");
  await page.click(organize(page));
  assert.equal(organize(page).getAttribute("aria-pressed"), "false");
});

const rowClasses = (page: Page, name: string) => [...rowOf(page, name).classList].filter((c) => c !== "organizer-odd" && c !== "organizer-focus").sort();

// #2795. Mutation: `setKeyed(false)` dropped from the click: the clicked row keeps `organizer-focus`.
test("a row picked and unpicked has the same classes as one never picked, and the first row carries no outline", async () => {
  const page = await open();
  const before = [...rowOf(page, "Birch Lane").classList];
  assert.equal(page.findAll((element) => element.matches(".organizer-focus")).length, 0);
  await page.click(titleOf(page, "Birch Lane"));
  assert.equal(rowOf(page, "Birch Lane").classList.contains("organizer-picked"), true);
  await page.click(titleOf(page, "Birch Lane"));
  assert.deepEqual([...rowOf(page, "Birch Lane").classList], before);
  assert.equal(page.findAll((element) => element.matches(".organizer-focus")).length, 0);
});

// #2795. Mutation: the keys' `setKeyed(true)` dropped: no row shows where the keys are.
test("the arrow keys outline the row they stand on, and a click takes the outline away", async () => {
  const page = await open();
  const scroll = page.findAll((element) => element.matches(".organizer-scroll"))[0];
  await page.press(scroll, "ArrowDown");
  assert.equal(rowOf(page, "Birch Lane").classList.contains("organizer-focus"), true);
  await page.click(titleOf(page, "Cedar Hall"));
  assert.equal(page.findAll((element) => element.matches(".organizer-focus")).length, 0);
});

// #2795. Mutation: the parity class dropped, or a kind class put back: the classes differ.
test("rows alternate between two shades by position and carry no class of their kind or mark", async () => {
  const page = await open();
  const odd = ["Amber Coast", "Birch Lane", "Cedar Hall", "Dusk Ward"].map((name) => rowOf(page, name).classList.contains("organizer-odd"));
  assert.deepEqual(odd, [false, true, false, true]);
  assert.deepEqual(rowClasses(page, "Cedar Hall"), rowClasses(page, "Amber Coast"));
  await page.click(cell(page, "Amber Coast", "Profile uhd"));
  assert.deepEqual(rowClasses(page, "Amber Coast"), rowClasses(page, "Cedar Hall"));
});

// #2795. Mutation: the word of the kind drawn again beside the glyph, or both kinds drawn as one glyph.
test("the kind column draws a glyph for a Show and another for a Film, no word", async () => {
  const page = await open();
  const mark = (name: string) => rowOf(page, name).querySelector(".organizer-kind .kind-mark") as HTMLElement;
  assert.equal(mark("Cedar Hall").className, "kind-mark kind-mark-show");
  assert.equal(mark("Cedar Hall").getAttribute("aria-label"), "Show");
  assert.equal(mark("Amber Coast").className, "kind-mark kind-mark-film");
  assert.equal(words(rowOf(page, "Amber Coast").querySelector(".organizer-kind") as HTMLElement), "");
});

const headOf = (page: Page, word: string) => [...headsOf(page).children].find((element) => words(element).startsWith(word)) as HTMLElement;

// #2795. Mutation: the title attribute dropped from the Locked head, or the same line for both.
test("hovering Locked and Remove says what each means, one line", async () => {
  const page = await open();
  assert.equal(headOf(page, "Locked").title, "The files held are kept. No Release replaces them.");
  assert.equal(headOf(page, "Remove").title, "Removes the Title, its files stay on disk");
});

// #2868. Mutation: the Target head back to no title attribute.
test("hovering Target says what it measures, one line", async () => {
  const page = await open();
  assert.equal(headOf(page, "Target").title, "Size per hour against the Level's target");
});

// #2868. Mutation: the group name dropped from the head of Profile or Media path.
test("the Profile and Media path groups are named in the head", async () => {
  const page = await open();
  assert.deepEqual(page.findAll((element) => element.className === "organizer-group-name").map(words), ["Profile", "Media path"]);
});

// #2868. Mutation: `withoutYear` dropped from the title cell.
test("a name that carries its year reads it once", async () => {
  const named = row("title_paradise", "Paradise (2025)");
  named.title.year = 2025;
  const page = await open({ title_list: { items: [named], total: 1, next_offset: null, all: 1, media_paths: [] } });
  assert.equal(words(titleOf(page, "Paradise")), "Paradise 2025");
});

// #2795. Mutation: the setting not read: the head stays Remove.
test("the column reads Delete with engine.delete_removed_files on and Remove with it off", async () => {
  const off = await open();
  assert.equal(words(headOf(off, "Remove")), "Remove");
  assert.equal(cell(off, "Dusk Ward", "Remove") !== null, true);
  const on = await open({ settings_get: settings(true) });
  assert.equal(words(headOf(on, "Delete")), "Delete");
  assert.equal(headOf(on, "Delete").title, "Removes the Title and deletes its files");
  await on.click(cell(on, "Dusk Ward", "Delete"));
  await on.click(apply(on));
  assert.deepEqual(groupHeads(), ["Deletions · 1"]);
  assert.equal(headOf(on, "Remove"), undefined);
});

// #2795. Mutation: ROW back to 44: the first row's height and the second's top differ.
test("a row is 40px high", async () => {
  const page = await open();
  assert.equal(rowOf(page, "Birch Lane").style.top, "40px");
});

// ---- Library Doctor (#2928)

/** A finding on the row's one file. */
const finding = (file: string, kind: string, more: { found?: number; listed?: number; ignored?: boolean } = {}) => ({
  kind, media_file_id: file, media_path_id: "films", path: `${file}.mkv`, found_minutes: more.found ?? null, listed_minutes: more.listed ?? null,
  reason: null, other: null, ignored: more.ignored ?? false,
});

/** Dusk Ward, the oldest row, holds a short file and Birch Lane an ignored long one, once `found()` is true. */
function doctor() {
  let ran = false;
  const rows = () =>
    ROWS.map((r) =>
      !ran ? r
      : r.title.id === "title_dusk" ? { ...r, findings: [finding("media_file_dusk", "short", { found: 16, listed: 147 })] }
      : r.title.id === "title_birch" ? { ...r, findings: [finding("media_file_birch", "long", { found: 91, listed: 57, ignored: true })] }
      : r,
    );
  const answer: Answers = {
    title_list: () => ({ items: rows(), total: ROWS.length, next_offset: null, all: ROWS.length, media_paths: [] }),
    library_scan: () => {
      ran = true;
      return { started_at: "2026-12-20T00:00:00Z", media_paths: ["films", "shows", "archive"] };
    },
  };
  return answer;
}

/** Run Doctor, and the page's re-read once the scan answered. */
const runDoctor = (page: Page) => stepped(() => page.click(page.find<HTMLButtonElement>("Run Doctor", "BUTTON")));
const columnHeads = (page: Page) => [...headsOf(page).children].map((element) => element.className);
const openFiles = (page: Page, name: string) => page.click(rowOf(page, name).querySelector<HTMLElement>("[data-open]") as HTMLElement);
const fileLine = (page: Page) => page.findAll((element) => element.matches(".organizer-file"))[0];
const fileButton = (page: Page, word: string) => [...fileLine(page).querySelectorAll("button")].find((button) => words(button) === word) as HTMLElement;

// #2928. Mutation: `ORDERS.findings` renamed away: Dusk Ward is not first. The column check guards #2928's no-new-column ask.
test("Run Doctor scans every Media path through library_scan, keeps the columns and sorts findings first", async () => {
  const page = await open(doctor());
  const before = columnHeads(page);
  await runDoctor(page);
  await settle();
  assert.deepEqual(sent().filter((call) => call.name === "library_scan"), [{ name: "library_scan", args: {} }]);
  assert.match(page.address(), /sort=findings/);
  assert.deepEqual(columnHeads(page), before);
  assert.deepEqual(shownNames(page), ["Dusk Ward", "Amber Coast", "Birch Lane", "Cedar Hall"]);
  assert.equal(page.find<HTMLSelectElement>("Sort", "SELECT").value, "findings");
});

// #2928. Mutation: the tint read from `row.findings`, ignored ones too: Birch Lane carries it.
test("a row with a finding is tinted and names it after the year; one whose findings are ignored reads Ignored untinted", async () => {
  const page = await open(doctor());
  await runDoctor(page);
  await settle();
  assert.match(words(titleOf(page, "Dusk Ward")), /^Dusk Ward 2001short · 16 \/ 147 min/);
  assert.ok(rowOf(page, "Dusk Ward").classList.contains("organizer-finding"));
  assert.match(words(titleOf(page, "Birch Lane")), /Ignored/);
  assert.ok(!rowOf(page, "Birch Lane").classList.contains("organizer-finding"));
  assert.ok(!rowOf(page, "Amber Coast").classList.contains("organizer-finding"));
});

// #2928. Mutation: Opened drawing no Replace: the line reads no Replace.
test("the row's expansion lists the file with its finding, Replace and Ignore on its line", async () => {
  const page = await open(doctor());
  await runDoctor(page);
  await settle();
  await openFiles(page, "Dusk Ward");
  assert.equal(words(fileLine(page)), "media_file_dusk.mkvshort · 16 / 147 minReplaceIgnore");
  await page.click(fileButton(page, "Replace"));
  assert.equal(fileButton(page, "Replace").getAttribute("aria-pressed"), "true");
  assert.match(words(titleOf(page, "Dusk Ward")), /Replace/);
  assert.equal(foot(page, "file:replace"), "Replace 1");
  assert.equal(words(apply(page)), "Apply · 1 replace");
  assert.deepEqual(sent().filter((call) => call.name === "task_add"), []);
});

// #2928. Mutation: Library's effect that drops the marks removed: Apply still reads an ignore.
test("file marks reset when the operator leaves Organize mode", async () => {
  const page = await open(doctor());
  await runDoctor(page);
  await settle();
  await openFiles(page, "Dusk Ward");
  await page.click(fileButton(page, "Ignore"));
  assert.equal(words(apply(page)), "Apply · 1 ignore");
  await page.click(organize(page));
  await page.click(organize(page));
  assert.equal(words(apply(page)), "Apply");
});

// #2928. Mutation: `changesOf` leaving out the Replace marks: task_add carries no file.replace.
test("Apply queues one task per mark: file.replace, and file.ignore with ignored false for Unignore", async () => {
  const plans = (args: Record<string, unknown>) => ({ items: (args.changes as object[]).map((_, i) => ({ task_ids: [`task_${i}`], refused: null, searches: null, deletes_files: null })) });
  const page = await open({ ...doctor(), task_add: plans });
  await runDoctor(page);
  await settle();
  await openFiles(page, "Dusk Ward");
  await page.click(fileButton(page, "Replace"));
  await openFiles(page, "Birch Lane");
  await page.click(fileButton(page, "Unignore"));
  await page.click(apply(page));
  assert.deepEqual(groupHeads(), ["Replace · 1", "Ignore · 1"]);
  await page.click(dialogOf().querySelector<HTMLElement>(".apply-actions button.primary") as HTMLElement);
  assert.deepEqual(sent().filter((call) => call.name === "task_add"), [
    {
      name: "task_add",
      args: {
        changes: [
          { kind: "file.replace", media_file_id: "media_file_dusk" },
          { kind: "file.ignore", media_file_id: "media_file_birch", ignored: false },
        ],
      },
    },
  ]);
  assert.equal(apply(page).disabled, true);
});
