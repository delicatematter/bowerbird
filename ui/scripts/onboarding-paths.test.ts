// pnpm test
// #2519: onboarding's Media paths step asks for one folder per kind, with a same-folder switch.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, refusal, words, type Answers, type Page } from "./page.ts";

after(done);

type Step = ComponentType<{ onNext: () => void; kinds?: readonly string[] }>;
const { MediaPathsStep } = await load<{ MediaPathsStep: Step }>("pages/MediaPathsStep.tsx");
const { MEDIA_PATH_PROMISE } = await load<typeof import("../src/words.ts")>("words.ts");

const SAVED = { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] };
const FOLDERS = ["/media/films", "/media/shows", "/media/books"];

const answers = (item: unknown = null, more: Answers = {}): Answers => ({
  config_list: { kinds: [{ kind: "library", folder: "library", items: item ? [{ id: "library", item, errors: [] }] : [] }] },
  media_path_check: ({ path }) =>
    FOLDERS.includes(path as string)
      ? { folder: true, found: { filesystem: "zfs", methods: ["hardlink", "copy"], fell_back: [], read_only: false } }
      : { folder: false, error: "no folder there" },
  settings_save: SAVED,
  ...more,
});

let nexts = 0;
const step = (kinds?: readonly string[]) => () => createElement(MediaPathsStep, { onNext: () => nexts++, kinds });

const slots = (page: Page) => page.findAll((element) => element.classList.contains("kind-slot"));
const next = (page: Page) => page.find<HTMLButtonElement>("Next", "button");
const pick = async (page: Page, label: string, folder: string) => {
  const input = page.find<HTMLInputElement>(label, "input");
  await page.type(input, folder);
  await page.leave(input);
};
const saves = () => calls.filter((call) => call.name === "settings_save").map((call) => (call.args.config as { item: Record<string, unknown> }[])[0]?.item);

// Mutations: `allReady` true always (Next on at once); the switch ignored when saving (two Media paths sent).
test("Next stays off until each slot has a found folder; the same-folder switch saves one Media path for both", async () => {
  const page = await mount(step(), "/start", answers());
  assert.equal(next(page).disabled, true);
  assert.match(page.text(), /Pick a folder for films and for shows/);
  await pick(page, "Folder for films", "/media/films");
  assert.match(words(slots(page)[0] as HTMLElement), /Found/);
  // #2946: the probe's method is not what placement uses, so none is shown.
  assert.doesNotMatch(words(slots(page)[0] as HTMLElement), /Hard link/);
  assert.equal(next(page).disabled, true);
  await pick(page, "Folder for shows", "/nowhere");
  assert.match(words(slots(page)[1] as HTMLElement), /No folder/);
  assert.equal(next(page).disabled, true);
  await page.click(page.find("Same folder as films", "button"));
  assert.equal(next(page).disabled, false);
  assert.doesNotMatch(page.text(), /Pick a folder/);
  await page.click(next(page));
  assert.deepEqual(saves(), [{ media_paths: [{ id: "films", path: "/media/films" }], default_for_films: "films", default_for_shows: "films" }]);
});

// Mutations: rules added to each new Media path; one save per folder.
test("two folders save two Media paths with no rules and both defaults in one save", async () => {
  nexts = 0;
  const page = await mount(step(), "/start", answers());
  await pick(page, "Folder for films", "/media/films");
  await pick(page, "Folder for shows", "/media/shows/");
  await page.click(next(page));
  assert.deepEqual(saves(), [
    {
      media_paths: [
        { id: "films", path: "/media/films" },
        { id: "shows", path: "/media/shows" },
      ],
      default_for_films: "films",
      default_for_shows: "shows",
    },
  ]);
  assert.equal(nexts, 1);
});

// Mutation: a paragraph added under the boxes: the prose list grows.
test("the step shows the lead and the promise, and no other prose", async () => {
  const page = await mount(step(), "/start", answers());
  const prose = page
    .findAll((element) => ["P", "LI", "H2", "STRONG"].includes(element.tagName) && !element.closest(".kind-slot, .actions"))
    .map(words);
  assert.deepEqual(prose, [
    "Where your films and shows live",
    "Pick the folder that holds your films and the one that holds your shows. They can be the same folder. Bowerbird files new downloads into them.",
    "A film or show is added",
    "Folders for a Tag, such as stand-up, are tried first",
    "None fits: it goes to its default below",
    // #2558: one constant, each sentence true in Shadow and Active (BEHAVIORS.md 8.2, 8.5, 8.11).
    MEDIA_PATH_PROMISE.lead,
    MEDIA_PATH_PROMISE.rest,
    "Folders for stand-up, documentaries or kids: add them after setup in Settings › Library.",
  ]);
});

// Mutation: a literal pair of slots, or the switch on the first slot too.
test("fed three kinds, the step draws three slots, the later two each with a same-folder switch", async () => {
  const page = await mount(step(["film", "show", "book"]), "/start", answers());
  assert.deepEqual(
    slots(page).map((slot) => [slot.getAttribute("aria-label"), slot.querySelector("[role=switch]")?.getAttribute("aria-label") ?? null]),
    [
      ["Films", null],
      ["Shows", "Same folder as films"],
      ["Books", "Same folder as films"],
    ],
  );
  assert.match(page.text(), /Pick a folder for films, for shows and for books/);
  await pick(page, "Folder for films", "/media/films");
  await pick(page, "Folder for shows", "/media/shows");
  await pick(page, "Folder for books", "/media/books");
  await page.click(next(page));
  assert.deepEqual(saves()[0]?.default_for_books, "books");
});

// Mutation: the slots read empty on return: Next off again.
test("coming back with both defaults set shows each default's folder and name, Next on", async () => {
  nexts = 0;
  const item = { media_paths: [{ id: "media", path: "/media/all" }], default_for_films: "media", default_for_shows: "media" };
  const page = await mount(step(), "/start", answers(item, { media_path_check: { folder: false, error: "no folder there" } }));
  assert.equal(page.find<HTMLInputElement>("Folder for films", "input").value, "/media/all");
  assert.equal(page.find("Same folder as films", "button").getAttribute("aria-checked"), "true");
  assert.deepEqual(
    slots(page).map((slot) => slot.querySelector(".folder-name code")?.textContent),
    ["media", "media"],
  );
  assert.equal(next(page).disabled, false);
  await page.click(next(page));
  assert.deepEqual(saves(), [], "nothing changed, nothing saved");
  assert.equal(nexts, 1);
});

// Mutation: the refusal drawn in the box under the step: the slot reads none.
test("a refused folder's words stand under its slot's input", async () => {
  const refused = { ...SAVED, errors: [{ kind: "library", id: "library", field: "media_paths.shows.path", message: "a folder apart from the save path" }] };
  const page = await mount(step(), "/start", answers(null, { settings_save: refused }));
  await pick(page, "Folder for films", "/media/films");
  await pick(page, "Folder for shows", "/media/shows");
  await page.click(next(page));
  assert.match(words(slots(page)[1] as HTMLElement), /A folder apart from the save path/);
  assert.doesNotMatch(words(slots(page)[0] as HTMLElement), /apart/);
});

// Mutation: every asked folder remembered: the second leave asks nothing and Next stays off.
test("a folder made after No folder is found when the field is left again", async () => {
  let made = false;
  const page = await mount(step(), "/start", answers(null, { media_path_check: () => (made ? { folder: true } : { folder: false, error: "no folder there" }) }));
  await pick(page, "Folder for films", "/media/films");
  await page.click(page.find("Same folder as films", "button"));
  assert.match(words(slots(page)[0] as HTMLElement), /No folder/);
  assert.equal(next(page).disabled, true);
  made = true;
  await page.leave(page.find<HTMLInputElement>("Folder for films", "input"));
  assert.match(words(slots(page)[0] as HTMLElement), /Found/);
  assert.equal(next(page).disabled, false);
});

// Mutation: a failed call recorded as a found folder: Next turns on.
test("a check that fails reads Check failed and keeps Next off", async () => {
  const page = await mount(step(), "/start", answers(null, { media_path_check: refusal("unavailable", "the server is down", 503) }));
  await pick(page, "Folder for films", "/media/films");
  await page.click(page.find("Same folder as films", "button"));
  assert.match(words(slots(page)[0] as HTMLElement), /Check failed/);
  assert.equal(next(page).disabled, true);
});
