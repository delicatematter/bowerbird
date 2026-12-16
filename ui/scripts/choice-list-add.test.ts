// node --test scripts/
// #2029: adding to a list of choices adds nothing until one is picked; typing narrows what is offered.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const LANGUAGES = field("engine.languages", "list", {
  item: field("", "choice", { choices: ["afrikaans", "english", "hungarian", "portuguese", "spanish"] }),
});

async function languages(): Promise<Page> {
  return mount(() => createElement(SettingsSubpage, { page: "profiles", user: USER, onChanged: () => {} }), "/settings/profiles", {
    settings_get: { fields: [field("engine", "group", { fields: [LANGUAGES] })], values: { engine: { languages: ["english"] } }, origins: {} },
    settings_save: { change: "1 setting", config: [], errors: [], restarts: [], secrets: [], settings: [] },
    profile_list: { profiles: [], new_want_profile_id: "made-up", titles: {} },
    config_list: { kinds: [] },
  });
}

const rows = (page: Page) => page.findAll((element) => element.matches("[aria-label='engine.languages'] select")).map((select) => (select as HTMLSelectElement).value);
const box = (page: Page) => page.find<HTMLInputElement>("Add to engine.languages", "input");
const offered = (page: Page) =>
  [...(document.getElementById(box(page).getAttribute("list") ?? "")?.querySelectorAll("option") ?? [])].map((option) => option.value);

// Mutation: ListInput's AddEntryButton for a choice list: a row reading Afrikaans appears at once.
test("Add on a list of choices adds no row until one is picked", async () => {
  const page = await languages();
  assert.deepEqual(rows(page), ["english"]);
  // English is already in the list, so it is not offered again.
  assert.deepEqual(offered(page), ["Afrikaans", "Hungarian", "Portuguese", "Spanish"]);
  await page.click(page.find("Add", "button"));
  assert.deepEqual(rows(page), ["english"]);
  await page.type(box(page), "Portuguese");
  await page.click(page.find("Add", "button"));
  assert.deepEqual(rows(page), ["english", "portuguese"]);
  assert.equal(box(page).value, "");
  assert.equal(calls.some((call) => call.name === "settings_save"), false);
});

// Mutation: `choicesMatching` returning every choice: all four stay offered.
test("typing narrows the choices, and Enter takes the one left", async () => {
  const page = await languages();
  await page.type(box(page), "an");
  assert.deepEqual(offered(page), ["Afrikaans", "Hungarian", "Spanish"]);
  // Several left: Enter takes none.
  await page.press(box(page), "Enter");
  assert.deepEqual(rows(page), ["english"]);
  await page.type(box(page), "hun");
  assert.deepEqual(offered(page), ["Hungarian"]);
  await page.press(box(page), "Enter");
  assert.deepEqual(rows(page), ["english", "hungarian"]);
});
