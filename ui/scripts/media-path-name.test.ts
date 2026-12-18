// pnpm test
// #1475: the Media path form takes a name as typed and refuses one beside it, never as a raw key.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { MEDIA_PATH_PROMISE } = await load<typeof import("../src/words.ts")>("words.ts");
const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const settings = () => createElement(SettingsSubpage, { page: "library", user: USER, onChanged: () => {} });

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const saved = { change: null, config: [], errors: [], restarts: [], secrets: [], settings: [] };

const answers: Answers = {
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  config_list: { kinds: [{ kind: "library", folder: "config/library", items: [] }] },
  config_schema: {
    fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] },
    kinds: {},
  },
  media_path_check: { folder: true },
  settings_save: saved,
};

const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");

const fill = async (page: Page, name: string) => {
  if (!dialog()) await page.click(page.find("Add Media path", "button"));
  const input = dialog()?.querySelector<HTMLInputElement>("input[aria-label=id]") as HTMLInputElement;
  await page.type(input, name);
  // Add waits for a found folder (#2604).
  const path = dialog()?.querySelector<HTMLInputElement>("input[aria-label=path]") as HTMLInputElement;
  await page.type(path, "/srv/films");
  await page.leave(path);
  return input;
};

/** The id field's refusal. */
const beside = () => dialog()?.querySelector("[data-key=id] .field-error")?.textContent ?? undefined;

const addButton = () => [...(dialog()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((button) => button.textContent === "Add") as HTMLButtonElement;

const sentIds = () =>
  calls
    .filter((call) => call.name === "settings_save")
    .map((call) => (call.args as { config: { item: { media_paths: { id: string }[] } }[] }).config[0]?.item.media_paths[0]?.id);

test("a name typed with capitals and a space is taken lowercase, a space as -", async () => {
  const page = await mount(settings, "/settings/library", answers);
  const name = await fill(page, "My Films");
  assert.equal(name.value, "my-films");
  assert.equal(beside(), undefined);
  await page.click(addButton());
  assert.deepEqual(sentIds(), ["my-films"]);
});

// #1911: the Name follows the one rule a Profile's does, so nothing typed is half made and then refused.
test("a name typed with brackets and other signs is made whole and sent", async () => {
  const page = await mount(settings, "/settings/library", answers);
  const name = await fill(page, "_Films (HD)!");
  assert.equal(name.value, "films-hd");
  assert.equal(beside(), undefined);
  await page.click(addButton());
  assert.deepEqual(sentIds(), ["films-hd"]);
});

// #2558: the promise onboarding's Media paths step makes, from its one constant.
// Mutation: the dialog without MediaPathPromise.
test("the Add Media path dialog says what onboarding says about files already in the folder", async () => {
  const page = await mount(settings, "/settings/library", answers);
  await fill(page, "films");
  const promise = dialog()?.querySelector(".media-path-promise");
  assert.deepEqual(
    [...(promise?.children ?? [])].map(words),
    [MEDIA_PATH_PROMISE.lead, MEDIA_PATH_PROMISE.rest],
  );
});

// #2618, mutation: Add enabled whatever the check's `overlaps` says: Add is live and the refusal is not drawn.
test("a folder the check says overlaps another Media path or an own folder is refused before Add is live", async () => {
  const why = "A folder that does not hold Media path standup";
  const page = await mount(settings, "/settings/library", { ...answers, media_path_check: { folder: true, overlaps: why } });
  await fill(page, "everything");
  assert.equal(dialog()?.querySelector(".folder-state")?.firstChild?.textContent, "Overlaps");
  assert.equal(dialog()?.querySelector(".folder-state .field-error")?.textContent, why);
  assert.equal(addButton().disabled, true);
  assert.deepEqual(calls.filter((call) => call.name === "settings_save"), []);
  const asked = calls.filter((call) => call.name === "media_path_check").map((call) => call.args);
  assert.deepEqual(asked, [{ path: "/srv/films" }]);
});
