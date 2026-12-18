// pnpm test
// #1610: a Config item's add form takes a Name as the Media path forms do (#1475). #1911: whatever is typed becomes a valid Name.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { calls, done, load, mount, type Page } from "./page.ts";

after(done);

const { ConfigItemForm } = await load<{ ConfigItemForm: ComponentType<{ kind: string; id?: string; back: { to: string; label: string }; onDone: () => void }> }>("pages/SettingsBlocks.tsx");
/** A Config item's form on a page of its own, as a Tracker's is; `new` adds one. */
const ProfilePage = ({ id }: { id: string }) =>
  createElement(ConfigItemForm, { kind: "profile", id: id === "new" ? undefined : id, back: { to: "/settings/storage", label: "Storage" }, onDone: () => {} });

const LEVELS = { key: "levels", shape: "list", nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null } as Field;

const answers = {
  profile_list: { profiles: [], titles: {} },
  config_schema: { fields: { profile: [LEVELS] } },
  config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "taken-one", errors: [], item: {} }] }] },
  settings_save: { change: null, config: [], errors: [], restarts: [], secrets: [], settings: [] },
};

const open = () => mount(() => createElement(ProfilePage, { id: "new" }), "/settings/storage", answers);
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

// #1911: a Name was turned lowercase and joined, then refused for its brackets.
test("a Name typed with brackets and other signs is made whole, and Add sends it", async () => {
  const page = await open();
  await page.type(nameInput(page), "My 1080p (Small)!");
  assert.equal(nameInput(page).value, "my-1080p-small");
  assert.equal(beside(page), undefined);
  await page.click(add(page));
  const sent = calls.filter((call) => call.name === "settings_save").map((call) => (call.args as { config: { id: string }[] }).config[0]?.id);
  assert.deepEqual(sent, ["my-1080p-small"]);
});

test("a Name is made one the server takes as typed, and a taken one is refused beside it, with Add off", async () => {
  const page = await open();
  for (const [typed, made] of [["_Best", "best"], ["Café  Crème", "cafe-creme"], ["a".repeat(120), "a".repeat(100)]]) {
    await page.type(nameInput(page), typed);
    assert.equal(nameInput(page).value, made, typed);
    assert.equal(beside(page), undefined, typed);
  }
  await page.type(nameInput(page), "taken-one");
  await page.leave(nameInput(page));
  assert.equal(beside(page), "Taken");
  assert.equal(add(page).disabled, true);
});
