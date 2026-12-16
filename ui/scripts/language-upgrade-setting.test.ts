// node --test scripts/
// #2103, statement 2.9: the Profiles page shows `engine.upgrade_language_when_done` beside `engine.languages`, a switch
// with its help mark, and Save sends it. The server's read-back is `a_live_key_saved_restarts_nothing`.
// Mutation: the key dropped from settings-homes.json's Profiles page fails it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount } from "./page.ts";

after(done);

const KEY = "engine.upgrade_language_when_done";
const TIPS = JSON.parse(readFileSync(new URL("tooltips.json", import.meta.url), "utf8")) as Record<string, string>;

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", example: null, ...more }) as Field;

const ENGINE = field("engine", "group", {
  fields: [
    field("engine.delete_removed_files", "switch", { description: TIPS["settings: engine.delete_removed_files"] }),
    field("engine.languages", "list", { item: field("", "choice", { choices: ["original", "english"] }), description: TIPS["settings: engine.languages"] }),
    field(KEY, "switch", { default: true, description: TIPS[`settings: ${KEY}`] }),
  ],
});

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

test("the switch shows on the Profiles page with its help mark, and Save sends it", async () => {
  const values = { engine: { delete_removed_files: false, languages: ["original"], upgrade_language_when_done: true } };
  const page = await mount(() => createElement(SettingsSubpage, { page: "profiles", user: USER, onChanged: () => {} }), "/settings/profiles", {
    profile_list: { profiles: [], new_want_profile_id: null, titles: {} },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [] }] },
    config_schema: { fields: { profile: [] }, kinds: {} },
    settings_get: { fields: [ENGINE], values, origins: {}, restarting: false },
    settings_save: { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [KEY] },
  });

  assert.ok(TIPS[`settings: ${KEY}`].length <= 60, "a tip of 60 characters at most");
  const keys = page.findAll((element) => element.matches(".field-key") && element.textContent?.startsWith(KEY) === true);
  assert.ok(keys.length > 0, "the raw key");
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === `About ${KEY}`).length, 1, "its help mark");
  assert.equal(page.findAll((element) => element.matches(".field-key") && element.textContent?.startsWith("engine.delete_removed_files") === true).length, 0, "the Library's key stays there");

  const toggle = page.find(KEY, "button");
  assert.equal(toggle.getAttribute("aria-checked"), "true", "on");
  await page.click(toggle);
  await page.click(page.find("Save", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args.values);
  assert.deepEqual(saved, [{ [KEY]: false }]);
});
