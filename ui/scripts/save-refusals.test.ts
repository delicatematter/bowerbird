// pnpm test
// #1602: each refusal a save answers reads beside what it names, where the input has no place of its own for it.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, SaveFieldError, User } from "../src/types.ts";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

const { ConfigItemForm } = await load<{ ConfigItemForm: ComponentType<{ kind: string; id?: string; back: { to: string; label: string }; onDone: () => void }> }>("pages/SettingsBlocks.tsx");
/** A Config item's form on a page of its own, as a Tracker's is; `new` adds one. */
const ProfilePage = ({ id }: { id: string }) =>
  createElement(ConfigItemForm, { kind: "profile", id: id === "new" ? undefined : id, back: { to: "/settings/storage", label: "Storage" }, onDone: () => {} });
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");
type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

// A row holding a list is not flat, so the list is drawn as raw JSON.
const RULES = field("rules", "list", {
  item: field("", "group", { fields: [field("name", "text"), field("tags", "list", { item: field("", "text") })] }),
});
const LIMIT = field("limit", "group", { fields: [field("limit.calls", "frequency"), field("limit.burst", "integer")] });
const NOTE = field("note", "text", { nullable: true });
const PROFILE = { note: "made-up", limit: { calls: "10/m", burst: 5 }, rules: [{ name: "one", tags: ["a"] }, { name: "two", tags: [] }] };

/** The Profile page after an edit and a Save that `refused` answers. */
async function savedProfile(refused: Pick<SaveFieldError, "field" | "message">[]): Promise<Page> {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up" }), "/settings/storage", {
    profile_list: { profiles: [], titles: {} },
    config_schema: { fields: { profile: [NOTE, LIMIT, RULES] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: PROFILE }] }] },
    settings_save: { errors: refused.map((error) => ({ kind: "profile", id: "made-up", ...error })) },
  });
  await page.type(page.find<HTMLInputElement>("note", "input"), "changed");
  await page.click(page.find("Save", "button"));
  return page;
}

const at = (page: Page, key: string) => {
  const found = page.findAll((element) => element.dataset.key === key)[0];
  assert.ok(found, `nothing at ${key}`);
  return words(found);
};

test("each refusal inside a raw list reads under that list, with the key it names", async () => {
  const page = await savedProfile([
    { field: "rules.1", message: "needs a tag" },
    { field: "rules.0.tags.0", message: "not a tag" },
  ]);
  const box = page.find<HTMLTextAreaElement>("rules", "textarea").closest(".any-input");
  assert.ok(box);
  assert.match(words(box), /rules\.1 needs a tag/);
  assert.match(words(box), /rules\.0\.tags\.0 not a tag/);
});

test("a refusal naming a group reads on the group", async () => {
  const page = await savedProfile([{ field: "limit", message: "burst under calls" }]);
  assert.match(at(page, "limit"), /Burst under calls/);
});

test("a refusal naming one of a Tracker's rules reads on its rules", async () => {
  const rule = field("", "group", { fields: [field("kind", "choice", { choices: ["film", "show"] }), field("tags", "list", { item: field("", "text") })] });
  const item = { adapter: "lanternhall", site: { url: "https://lanternhall.example/" }, searching: { used_for: [{ kind: "film" }] } };
  const page = await mount(() => createElement(TrackerPage, { id: "lanternhall" }), "/settings/trackers/lanternhall", {
    adapter_list: { adapters: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 }, used_for: ["film", "show"] }] },
    tracker_list: {
      trackers: [{ id: "lanternhall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" }],
    },
    config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "lanternhall", errors: [], item }] }] },
    config_schema: {
      fields: {
        tracker: [
          field("site", "group", { required: true, fields: [field("site.url", "text", { required: true })] }),
          field("searching", "group", { fields: [field("searching.used_for", "list", { item: rule })] }),
        ],
      },
      kinds: {},
    },
    feed_list: { feeds: [] },
    media_path_list: { media_paths: [], tags: [] },
    settings_save: { errors: [{ kind: "tracker", id: "lanternhall", field: "searching.used_for.0.tags", message: "no such Tag" }] },
  });
  await page.type(page.find<HTMLInputElement>("site.url", "input"), "https://lanternhall.example/new");
  await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Save")[0] as HTMLElement);
  assert.match(at(page, "searching.used_for"), /No such Tag/);
});

// #1861: on a Settings page every refusal shows, and each goes with its cause.

const subpage = (name: string) => () => createElement(SettingsSubpage, { page: name, user: {} as User, onChanged: () => {} });
const SAVED = { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] };

const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");
const inDialog = (name: string) => {
  const found = [...(dialog()?.querySelectorAll<HTMLElement>("button, input") ?? [])].filter(
    (element) => element.getAttribute("aria-label") === name || element.textContent?.trim() === name,
  );
  assert.equal(found.length, 1, `one ${name} in the dialog`);
  return found[0] as HTMLElement;
};
const refusals = (where: Element) => [...where.querySelectorAll(".field-error")].map(words);

/** The Library page with one Media path; each settings_save answers the next of `answers`, and saves when it is empty. */
function library(answers: SaveFieldError[][], media_paths = [{ id: "library", path: "/srv/media" }]) {
  let item: unknown = { media_paths };
  return {
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
    config_list: () => ({ kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item }] }] }),
    config_schema: {
      fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] },
      kinds: {},
    },
    media_path_check: { folder: true },
    settings_get: { fields: [], values: {}, origins: {} },
    settings_save: (args: Record<string, unknown>) => {
      const errors = answers.shift() ?? [];
      if (errors.length === 0) item = (args.config as { item: unknown }[])[0].item;
      return { ...SAVED, errors };
    },
  };
}

const INSIDE = "Media path films is inside Media path library";
const refused = (field: string, message: string) => ({ kind: "library", id: "library", field, message }) as SaveFieldError;

async function addFilms(page: Page) {
  await page.click(page.find("Add Media path", "button"));
  await page.type(inDialog("id") as HTMLInputElement, "films");
  await page.type(inDialog("path") as HTMLInputElement, "/srv/media/films");
  await page.leave(inDialog("path") as HTMLInputElement);
  await page.click(inDialog("Add"));
  const box = dialog();
  assert.ok(box, "the dialog stays open");
  return box;
}

// #2222: the other half of an overlap, in the same words, reads once.
test("a refused Media path shows every refusal the save gave", async () => {
  const other = "Media path library holds the cache folder";
  const page = await mount(
    subpage("storage"),
    "/settings/storage",
    library([[refused("media_paths.films.path", INSIDE), refused("media_paths.library.path", INSIDE), refused("media_paths.library.path", other)]]),
  );
  const box = await addFilms(page);
  assert.deepEqual(refusals(box).sort(), [INSIDE, `media_paths.library.path ${other}`]);
});

// #2485: each half says what its own path takes, in its own words; the form still reads the overlap once.
test("an overlap's other half, in words of its own, does not read again in the place's form", async () => {
  const outside = "A folder outside Media path library";
  const hold = "A folder that does not hold Media path films";
  const elsewhere = "A folder that does not hold Media path films-hd";
  const page = await mount(
    subpage("storage"),
    "/settings/storage",
    library([[refused("media_paths.films.path", outside), refused("media_paths.library.path", hold), refused("media_paths.other.path", elsewhere)]]),
  );
  const box = await addFilms(page);
  assert.deepEqual(refusals(box).sort(), [outside, `media_paths.other.path ${elsewhere}`]);
});

// The Media paths are drawn apart from the Library's other fields, so a refusal under them shows with its key.
test("a Library save refused at a Media path shows that refusal", async () => {
  const fixture = library([[refused("media_paths.library.path", INSIDE)]]);
  fixture.config_schema.fields.library.push(field("note", "text"));
  const page = await mount(subpage("storage"), "/settings/storage", fixture);
  await page.type(page.find<HTMLInputElement>("note", "input"), "changed");
  await page.click(page.find("Save", "button"));
  assert.match(page.text(), new RegExp(`media_paths\\.library\\.path ${INSIDE}`));
});

// The saved Media path's half goes too: as saved it was refused only for the one edited.
test("both halves of an overlap go once the edited Media path changes", async () => {
  const page = await mount(subpage("storage"), "/settings/storage", library([[refused("media_paths.films.path", INSIDE), refused("media_paths.library.path", INSIDE)]]));
  const box = await addFilms(page);
  assert.deepEqual(refusals(box), [INSIDE]);
  await page.type(inDialog("path") as HTMLInputElement, "/srv/films");
  assert.deepEqual(refusals(box), []);
});

test("a refused edit stays while another field changes, and goes once it changes", async () => {
  const page = await savedProfile([{ field: "note", message: "too long" }]);
  await page.type(page.find<HTMLInputElement>("limit.burst", "input"), "6");
  assert.match(at(page, "note"), /Too long/);
  await page.type(page.find<HTMLInputElement>("note", "input"), "short");
  assert.doesNotMatch(at(page, "note"), /Too long/);
});

test("a refused Remove's banner goes once a later save of the Media paths succeeds", async () => {
  const paths = [
    { id: "library", path: "/srv/media" },
    { id: "films", path: "/srv/media/films" },
  ];
  const page = await mount(subpage("storage"), "/settings/storage", library([[refused("media_paths", INSIDE)]], paths));
  await page.click(page.find("Remove Media path library", "button"));
  await page.click(page.findAll((element) => element.matches(".confirm button.danger"))[0] as HTMLElement);
  assert.match(page.text(), new RegExp(INSIDE, "i"));
  await page.click(page.find("Edit Media path films", "button"));
  await page.type(inDialog("path") as HTMLInputElement, "/srv/films");
  await page.leave(inDialog("path") as HTMLInputElement);
  await page.click(inDialog("Save"));
  assert.equal(dialog(), null);
  assert.doesNotMatch(page.text(), new RegExp(INSIDE, "i"));
});

test("a section folded away opens when a save refuses a key in it", async () => {
  const stalled = field("downloads.replace_stalled_after", "span", { expects: "a length of time" });
  const page = await mount(subpage("downloads"), "/settings/downloads", {
    settings_get: { fields: [field("downloads", "group", { fields: [stalled] })], values: { downloads: { replace_stalled_after: "7d" } }, origins: {} },
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
    settings_save: { ...SAVED, errors: [{ field: "downloads.replace_stalled_after", message: "at most 30d" }] },
  });
  await page.type(page.find<HTMLInputElement>("downloads.replace_stalled_after", "input"), "90d");
  await page.click(page.find("Downloads", "button"));
  assert.equal(page.findAll((element) => element.dataset.key === "downloads.replace_stalled_after").length, 0, "folded away");
  await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Save")[0] as HTMLElement);
  assert.match(at(page, "downloads.replace_stalled_after"), /At most 30d/);
});
