// pnpm test
// #2917: Settings > Advanced > Matching lists primary matching, always on, then each `matching` key with its switch and
// explainer; unchecking one and saving sends it off. The engine tests of each key (`..._off`) show the check then stays off.
// Mutations: the primary row's switch enabled fails the first test; the switch writing nothing fails the save test; the
// generic section left in fails the once test.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const KEYS = ["name_with_id", "alias_language", "extras", "episode_name", "one_disc", "short_film", "audio", "audio_language", "replace_length"];

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const FIELDS = [
  field("matching", "group", {
    fields: KEYS.map((key) => field(`matching.${key}`, "switch", { default: true, description: `How \`${key}\` works.` })),
  }),
];

const ADA: User = { id: "usr_ada", email: "ada@example.com", display_name: "Ada", password: true, added_at: "2026-01-02T03:04:05Z" };

const answers: Answers = {
  settings_get: { fields: FIELDS, values: { matching: {} }, origins: {}, restarting: false },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: [] },
  system_info: { version: "0.1.0", commit: "unknown", install_id: "made-up-install", certificate: { state: "off" } },
  "/auth/session": { setup_needed: false, oidc: null, user: ADA },
  settings_save: { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] },
};

const open = () => mount(() => createElement(SettingsSubpage, { page: "advanced", user: ADA, onChanged: () => {} }), "/settings/advanced", answers);

test("Matching lists primary matching, always on, then every key with its switch and explainer", async () => {
  const page = await open();
  const primary = page.find("Primary matching", "button") as HTMLButtonElement;
  assert.equal(primary.getAttribute("aria-checked"), "true");
  assert.equal(primary.disabled, true);
  for (const key of KEYS) {
    const row = page.findAll((element) => element.matches(`[data-key='matching.${key}']`))[0];
    assert.ok(row, key);
    assert.equal(page.find(`matching.${key}`, "button").getAttribute("aria-checked"), "true", key);
    assert.equal(row.querySelector("td:last-child code")?.textContent, key, "the explainer's code in code font");
  }
});

test("each key is drawn once: the plain settings section is gone", async () => {
  const page = await open();
  assert.equal(page.findAll((element) => element.matches("[data-key='matching.extras']")).length, 1);
});

test("unchecking a key and saving sends it off", async () => {
  const page = await open();
  await page.click(page.find("matching.short_film", "button"));
  await page.click(page.find("Save", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args);
  assert.deepEqual(
    saved.map((save) => save.values),
    [{ "matching.short_film": false }],
  );
});
