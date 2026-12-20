// pnpm test
// #2029: adding to a list of choices adds nothing until one is picked; typing narrows what is offered.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { calls, done, load, mount, type Page } from "./page.ts";

after(done);

const { Tuner } = await load<{ Tuner: ComponentType }>("pages/Tuner.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

/** The Tuner, which draws `engine.languages`, with nothing else to show. */
const tuner = (fields: Field[]) => ({
  settings_get: { fields: [field("engine", "group", { fields })], values: { engine: { points: {}, min_increase: { film: 100, show: 100 }, languages: ["english"] } }, origins: {} },
  profile_list: { profiles: [], new_want_profile_id: "made-up", titles: {}, remove_refused: {} },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  title_list: { all: 0, items: [], media_paths: [], next_offset: null, total: 0 },
  tracker_list: { trackers: [] },
  adapter_list: { adapters: [] },
});
const LANGUAGES = field("engine.languages", "list", {
  item: field("", "choice", { choices: ["afrikaans", "english", "hungarian", "portuguese", "spanish"] }),
});

async function languages(): Promise<Page> {
  return mount(Tuner, "/settings/tuner", tuner([LANGUAGES]));
}

const rows = (page: Page) => page.findAll((element) => element.matches("[aria-label='Languages'] select")).map((select) => (select as HTMLSelectElement).value);
/** The Languages section's Add; the Profiles below have their own (#2986). */
const addLanguage = () => [...(document.querySelector(".tuner-languages")?.querySelectorAll("button") ?? [])].find((button) => button.textContent === "Add") as HTMLElement;
const box = (page: Page) => page.find<HTMLInputElement>("Add to Languages", "input");
const offered = (page: Page) =>
  [...(document.getElementById(box(page).getAttribute("list") ?? "")?.querySelectorAll("option") ?? [])].map((option) => option.value);

// Mutation: ListInput's AddEntryButton for a choice list: a row reading Afrikaans appears at once.
test("Add on a list of choices adds no row until one is picked", async () => {
  const page = await languages();
  assert.deepEqual(rows(page), ["english"]);
  // English is already in the list, so it is not offered again.
  assert.deepEqual(offered(page), ["Afrikaans", "Hungarian", "Portuguese", "Spanish"]);
  await page.click(addLanguage());
  assert.deepEqual(rows(page), ["english"]);
  await page.type(box(page), "Portuguese");
  await page.click(addLanguage());
  assert.deepEqual(rows(page), ["english", "portuguese"]);
  assert.equal(box(page).value, "");
  assert.equal(calls.some((call) => call.name === "settings_save" && !call.args.plan), false, "a plan writes nothing");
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

// #2078. Mutation: `choiceWords` ignoring the Field's `choice_names`: "Portuguese br" is offered and shown.
test("a choice reads by the name the server serves, in its row and in the Add box", async () => {
  const named = field("engine.languages", "list", {
    item: field("", "choice", { choices: ["english", "portuguese_br"], choice_names: ["English", "Portuguese (Brazil)"] }),
  });
  const page = await mount(Tuner, "/settings/tuner", tuner([named]));
  assert.deepEqual(offered(page), ["Portuguese (Brazil)"]);
  await page.type(box(page), "Portuguese (Brazil)");
  await page.click(addLanguage());
  assert.deepEqual(rows(page), ["english", "portuguese_br"]);
  const shown = page.findAll((element) => element.matches("[aria-label='Languages'] select")).map((select) => {
    const chosen = select as HTMLSelectElement;
    return chosen.options[chosen.selectedIndex]?.textContent;
  });
  assert.deepEqual(shown, ["English", "Portuguese (Brazil)"]);
});
