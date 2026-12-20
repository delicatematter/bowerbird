// pnpm test
// #2946: Settings > Storage. Unsorted Media paths dragged onto a Kind's column, the editor's rule rows with Add and the
// bin, the Probe line's four results, and the page's sections.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, isBin, load, mount, settle, words, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const NONE = { bytes: 0, files: 0, titles: 0 };
const SAVED = { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] };
type Rules = { kind: string; tags?: string[] }[];

const FILESYSTEM = field("storage.filesystem", "choice", { nullable: true, default: "plain", choices: ["zfs", "btrfs", "xfs", "plain"] });
const MEDIA_PATH = field("", "group", {
  fields: [field("id", "text"), field("path", "text"), field("storage", "group", { fields: [FILESYSTEM] }), field("placement", "list", { description: "Add a rule to take new Titles by Kind and Tags." })],
});
const LIBRARY_FIELDS = [field("media_paths", "list", { item: MEDIA_PATH }), field("auto_adopt", "switch", { default: true }), field("adopted_follow", "switch", { default: false })];

const PATHS: [string, Rules][] = [
  ["films", [{ kind: "film" }]],
  ["shows", [{ kind: "show" }]],
  ["animation", []],
];

const status = (id: string, placement: Rules) => ({
  media_path_id: id,
  path: `/srv/${id}`,
  placement,
  covered_by: [],
  default_for: [],
  remove_refused: [],
  takes_untagged: [],
  effective_methods: ["hardlink", "copy"],
  storage: { filesystem: null },
  probe: null,
  held: NONE,
});

const answers = (check: unknown = { folder: true, filesystem: { kind: "zfs", unsure: false } }): Answers => {
  let item: unknown = { media_paths: PATHS.map(([id, placement]) => ({ id, path: `/srv/${id}`, placement })), default_for_films: "films", default_for_shows: "shows" };
  return {
    media_path_list: { held: NONE, media_paths: PATHS.map(([id, placement]) => status(id, placement)), tags: [] },
    config_list: () => ({ kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item }] }] }),
    config_schema: { fields: { library: LIBRARY_FIELDS }, kinds: {} },
    media_path_check: check,
    settings_get: {
      fields: [field("engine", "group", { fields: [field("engine.delete_removed_files", "switch", { default: false })] })],
      values: { engine: { delete_removed_files: false } },
      origins: {},
    },
    settings_save: (args: Record<string, unknown>) => {
      item = (args.config as { item: unknown }[])[0].item;
      return SAVED;
    },
  };
};

const storage = () => createElement(SettingsSubpage, { page: "storage", user: {} as User, onChanged: () => {} });
const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");
const unsorted = () => document.querySelector<HTMLElement>(".media-tray.unsorted");
const unsortedIds = () => [...(unsorted()?.querySelectorAll<HTMLElement>(".media-card") ?? [])].map((card) => card.dataset.mediaPath);
const column = (kind: string) => document.querySelector<HTMLElement>(`.media-column[data-kind="${kind}"]`) as HTMLElement;
const saved = () => calls.filter((call) => call.name === "settings_save").map((call) => (call.args.config as { item: { media_paths: { id: string; placement?: Rules }[] } }[])[0].item);
const button = (where: HTMLElement, name: string) =>
  [...where.querySelectorAll<HTMLButtonElement>("button")].find((element) => words(element) === name || element.getAttribute("aria-label") === name) as HTMLButtonElement;
const ruleRows = () => [...(dialog()?.querySelectorAll<HTMLElement>(".rule-row") ?? [])];
const kinds = () => ruleRows().map((row) => (row.querySelector("select") as HTMLSelectElement).value);

async function fire(element: HTMLElement, name: string) {
  await act(async () => element.dispatchEvent(new Event(name, { bubbles: true, cancelable: true })));
  await settle();
}

/** Drags Unsorted `id` onto `kind`'s column. */
async function drag(id: string, kind: string) {
  const card = unsorted()?.querySelector<HTMLElement>(`[data-media-path="${id}"]`) as HTMLElement;
  await fire(card, "dragstart");
  await fire(column(kind), "dragover");
  assert.ok(column(kind).classList.contains("drop"), "the column shows it takes the drop");
  await fire(column(kind), "drop");
}

// Mutations: the tray without `unsorted` (red); the grip left out; the `?` dropped: each assertion fails.
test("Unsorted is drawn red, each row with a :: grip, under a ?", async () => {
  const page = await mount(storage, "/settings/storage", answers());
  assert.deepEqual(unsortedIds(), ["animation"]);
  assert.equal(words(unsorted()?.querySelector(".grip") as HTMLElement), "::");
  assert.ok(unsorted()?.querySelector(".media-column-head .help-mark"), "a ? beside Unsorted");
  assert.match(words(unsorted()?.querySelector(".media-column-head") as HTMLElement), /^Unsorted/);
  assert.doesNotMatch(page.text(), /Takes nothing new/);
});

// Mutations: the drop opening the editor with no rule; the editor titled "Media path animation"; Cancel saving: each fails.
test("a drop on Films opens the editor titled by the name alone with one Film rule; Cancel leaves it Unsorted", async () => {
  await mount(storage, "/settings/storage", answers());
  await drag("animation", "film");
  assert.ok(dialog());
  assert.equal(words(dialog()?.querySelector("h2") as HTMLElement), "animation");
  assert.deepEqual(kinds(), ["film"]);
  await act(async () => button(dialog() as HTMLElement, "Cancel").click());
  await settle();
  // The dropped rule makes the editor dirty, so Cancel asks first.
  assert.match(words(dialog() as HTMLElement), /Close without saving\?/);
  await act(async () => button(dialog() as HTMLElement, "Close").click());
  await settle();
  assert.equal(dialog(), null);
  assert.deepEqual(saved(), []);
  assert.deepEqual(unsortedIds(), ["animation"]);
});

// Mutation: Save without the dropped rule: the saved placement is empty.
test("Save after a drop on Shows saves the Media path with one Show rule", async () => {
  await mount(storage, "/settings/storage", answers());
  await drag("animation", "show");
  assert.deepEqual(kinds(), ["show"]);
  await act(async () => button(dialog() as HTMLElement, "Save").click());
  await settle();
  const animation = saved()[0]?.media_paths.find((entry) => entry.id === "animation");
  assert.deepEqual(animation?.placement, [{ kind: "show" }]);
});

// Mutations: Add writing no row; the bin removing the wrong row; the old `+ Rule` form back: each fails.
test("Add adds an empty rule row with its Kind focused, the bin removes one, and no None, + Rule or Add rule shows", async () => {
  const page = await mount(storage, "/settings/storage", answers());
  await page.click(page.find("Edit Media path animation", "button"));
  const box = dialog() as HTMLElement;
  assert.equal(ruleRows().length, 0);
  assert.doesNotMatch(words(box), /None|\+ Rule|Add rule/);
  await page.click(button(box, "Add rule"));
  await page.click(button(box, "Add rule"));
  assert.equal(ruleRows().length, 2);
  assert.equal(document.activeElement, ruleRows()[1].querySelector("select"));
  await page.choose(ruleRows()[0].querySelector("select") as HTMLSelectElement, "film");
  await page.type(ruleRows()[0].querySelector("input") as HTMLInputElement, "animation");
  await page.choose(ruleRows()[1].querySelector("select") as HTMLSelectElement, "show");
  const bin = ruleRows()[1].querySelector<HTMLElement>("button") as HTMLElement;
  assert.ok(isBin(bin));
  await page.click(bin);
  assert.deepEqual(kinds(), ["film"]);
  assert.equal((ruleRows()[0].querySelector("input") as HTMLInputElement).value, "animation");
  assert.doesNotMatch(words(dialog() as HTMLElement), /None|\+ Rule|Add rule/);
});

const probeLine = () => dialog()?.querySelector<HTMLElement>('[data-key="storage.filesystem"]') as HTMLElement;
const filesystem = () => probeLine().querySelector("select") as HTMLSelectElement;

async function probe(check: unknown | (() => Promise<unknown>)) {
  const page = await mount(storage, "/settings/storage", answers(check));
  await page.click(page.find("Edit Media path animation", "button"));
  assert.equal(filesystem().value, "plain", "unset reads Plain");
  assert.doesNotMatch(words(probeLine()), /\?/, "no ? before a probe");
  await page.click(button(probeLine(), "Probe"));
  return page;
}

// Mutations: the found kind not written; the button kept after a find: each fails.
test("a Probe that finds zfs selects it, shows a check mark and no button, and the row reads edited", async () => {
  await probe({ folder: true, filesystem: { kind: "zfs", unsure: false } });
  assert.equal(filesystem().value, "zfs");
  assert.ok(probeLine().querySelector(".probe-found"));
  assert.equal(button(probeLine(), "Probe"), undefined);
  assert.ok(probeLine().classList.contains("changed"));
  const check = calls.find((call) => call.name === "media_path_check");
  assert.deepEqual(check?.args, { path: "/srv/animation", media_path_id: "animation" });
});

// Mutation: unsure taken as found: no Unsure shows.
test("a Probe that cannot tell selects Plain and reads Unsure with a ?", async () => {
  await probe({ folder: true, filesystem: { kind: "plain", unsure: true } });
  assert.equal(filesystem().value, "plain");
  assert.match(words(probeLine()), /Unsure/);
  assert.equal(probeLine().querySelectorAll(".probe-found").length, 0);
  assert.equal(button(probeLine(), "Probe"), undefined);
});

// Mutation: a failure drawn as Unsure: no Failed shows and the button is gone.
test("a Probe that fails reads Failed with a ? and keeps its button", async () => {
  await probe({ folder: false, error: "no folder there" });
  assert.match(words(probeLine()), /Failed/);
  assert.ok(button(probeLine(), "Probe"));
  assert.equal(filesystem().value, "plain");
});

// Mutation: no spinner while the answer is out.
test("a running Probe shows a spinner in the button's place", async () => {
  let answer: (value: unknown) => void = () => {};
  const page = await mount(storage, "/settings/storage", answers(() => new Promise((resolve) => (answer = resolve))));
  await page.click(page.find("Edit Media path animation", "button"));
  await page.click(button(probeLine(), "Probe"));
  assert.ok(probeLine().querySelector(".spinner"));
  assert.equal(button(probeLine(), "Probe"), undefined);
  await act(async () => answer({ folder: true, filesystem: { kind: "btrfs", unsure: false } }));
  await settle();
  assert.equal(filesystem().value, "btrfs");
});

// Mutations: the Onboarding link back; the Library keys bare; the sections drawn as a fold: each fails.
test("the page links to no Onboarding or Import, shows library.* keys under a Library h2, and Engine is an h2", async () => {
  const page = await mount(storage, "/settings/storage", answers());
  assert.equal(page.findAll((element) => element.tagName === "A" && /Onboarding|Import/.test(words(element))).length, 0);
  const headings = page.findAll((element) => element.tagName === "H2").map(words);
  assert.ok(headings.includes("Library"), headings.join(", "));
  assert.ok(headings.includes("Engine"), headings.join(", "));
  const library = document.querySelector<HTMLElement>('[data-section="library"]') as HTMLElement;
  assert.match(words(library), /library\.auto_adopt/);
  assert.match(words(library), /library\.adopted_follow/);
  assert.equal(page.findAll((element) => element.getAttribute("aria-expanded") !== null && element.closest(".settings-form") !== null).length, 0);
  assert.equal(page.findAll((element) => element.tagName === "DETAILS").length, 0);
});

// As the server refuses a rule with no Kind. Mutation: `rowError` not passed: the refusal reads nowhere in the row.
test("a rule row left without a Kind shows the save's refusal in its row", async () => {
  const refused = { ...answers(), settings_save: { ...SAVED, errors: [{ kind: "library", id: "library", field: "media_paths.animation.placement.0.kind", message: "required" }] } };
  const page = await mount(storage, "/settings/storage", refused);
  await page.click(page.find("Edit Media path animation", "button"));
  await page.click(button(dialog() as HTMLElement, "Add rule"));
  await page.click(button(dialog() as HTMLElement, "Save"));
  assert.match(words(ruleRows()[0].querySelector(".field-error") as HTMLElement), /^Required/);
});
