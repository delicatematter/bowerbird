// node --test scripts/
// #1610: a Config item's add form takes a Name as the Media path forms do (#1475): lowercase as typed, refused beside it.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { calls, done, load, mount, type Page } from "./page.ts";

after(done);

const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");

const LEVELS = { key: "levels", shape: "list", nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null } as Field;

const answers = {
  profile_list: { profiles: [], new_want_users: {}, titles: {} },
  config_schema: { fields: { profile: [LEVELS] } },
  config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "taken-one", errors: [], item: {} }] }] },
  settings_save: { change: null, config: [], errors: [], restarts: [], secrets: [], settings: [] },
};

const open = () => mount(() => createElement(ProfilePage, { id: "new" }), "/settings/profiles/new", answers);
const nameRow = (page: Page) => page.findAll((element) => element.dataset.key === "id")[0];
const nameInput = (page: Page) => nameRow(page)?.querySelector("input") as HTMLInputElement;
const beside = (page: Page) => nameRow(page)?.querySelector(".field-error")?.textContent;
const add = (page: Page) => page.find<HTMLButtonElement>("Add", "button");

test("a Name typed with capitals and a space is taken lowercase, a space as -", async () => {
  const page = await open();
  await page.type(nameInput(page), "My Profile");
  assert.equal(nameInput(page).value, "my-profile");
  assert.equal(beside(page), undefined);
  await page.click(add(page));
  const sent = calls.filter((call) => call.name === "settings_save").map((call) => (call.args as { config: { id: string }[] }).config[0]?.id);
  assert.deepEqual(sent, ["my-profile"]);
});

test("a Name the server would refuse is refused beside it, with Add off", async () => {
  const page = await open();
  for (const [typed, problem] of [["best!", "only a-z 0-9 . _ -"], ["_best", "starts with a-z or 0-9"], ["taken-one", "taken"]]) {
    await page.type(nameInput(page), typed);
    assert.equal(beside(page), problem, typed);
    assert.equal(add(page).disabled, true, typed);
  }
});
