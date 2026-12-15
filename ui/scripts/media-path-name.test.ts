// node --test scripts/
// #1475: the first-start Media path form takes a Name as typed and refuses one beside it, never as a raw key.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, type Answers, type Page } from "./page.ts";

after(done);

const { Onboarding } = await load<{ Onboarding: ComponentType }>("pages/Onboarding.tsx");

const answers = (save: unknown): Answers => ({
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  config_list: { kinds: [{ kind: "library", folder: "config/library", items: [] }] },
  settings_save: save,
});

const saved = { change: null, config: [], errors: [], restarts: [], secrets: [], settings: [] };

const fill = async (page: Page, name: string) => {
  const [path, nameInput] = page.findAll((element) => element.tagName === "INPUT") as HTMLInputElement[];
  await page.type(path!, "/srv/made-up");
  await page.type(nameInput!, name);
  return nameInput!;
};

/** The Name label's refusal. */
const beside = (page: Page) => page.find(/^Name/, "label").querySelector(".field-error")?.textContent;

const sentIds = () =>
  calls
    .filter((call) => call.name === "settings_save")
    .map((call) => (call.args as { config: { item: { media_paths: { id: string }[] } }[] }).config[0]?.item.media_paths[0]?.id);

test("a Name typed with capitals and a space is taken lowercase, a space as -", async () => {
  const page = await mount(Onboarding, "/onboarding", answers(saved));
  const name = await fill(page, "My Films");
  assert.equal(name.value, "my-films");
  assert.equal(beside(page), undefined);
  await page.click(page.find("Add", "button"));
  assert.deepEqual(sentIds(), ["my-films"]);
});

test("a Name the server would refuse is refused beside it and not sent", async () => {
  const page = await mount(Onboarding, "/onboarding", answers(saved));
  await fill(page, "films!");
  assert.equal(beside(page), "only a-z 0-9 . _ -");
  assert.equal(page.find("Add", "button").hasAttribute("disabled"), true);
  await fill(page, "_films");
  assert.equal(beside(page), "starts with a-z or 0-9");
});
