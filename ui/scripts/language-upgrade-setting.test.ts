// pnpm test
// #2103, statement 2.9: the Tuner shows `engine.upgrade_language_when_done` beside `engine.languages`, a switch
// with its help mark, and Apply sends it. The server's read-back is `a_live_key_saved_restarts_nothing`.
// Mutation: the Tuner's `setting("upgrade_language_when_done")` dropped fails it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { calls, done, load, mount } from "./page.ts";

after(done);

const KEY = "engine.upgrade_language_when_done";
const TIPS = JSON.parse(readFileSync(new URL("tooltips.json", import.meta.url), "utf8")) as Record<string, string>;

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", example: null, ...more }) as Field;

const ENGINE = field("engine", "group", {
  fields: [
    field("engine.delete_removed_files", "switch", { description: TIPS["settings: engine.delete_removed_files"] }),
    field("engine.languages", "list", { item: field("", "choice", { choices: ["original", "english"] }), description: TIPS["settings: engine.languages"] }),
    field(KEY, "switch", { default: true, description: TIPS[`settings: ${KEY}`] }),
  ],
});

const { Tuner } = await load<{ Tuner: ComponentType }>("pages/Tuner.tsx");

test("the switch shows on the Tuner with its help mark, and Apply sends it", async () => {
  const values = { engine: { delete_removed_files: false, points: {}, min_increase: { film: 100, show: 100 }, languages: ["original"], upgrade_language_when_done: true } };
  const page = await mount(Tuner, "/settings/tuner", {
    profile_list: { profiles: [], new_want_profile_id: "made-up", titles: {}, remove_refused: {} },
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
    title_list: { all: 0, items: [], media_paths: [], next_offset: null, total: 0 },
    tracker_list: { trackers: [] },
    adapter_list: { adapters: [] },
    settings_get: { fields: [ENGINE], values, origins: {}, restarting: false },
    settings_save: { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [KEY] },
  });

  assert.ok(TIPS[`settings: ${KEY}`].length <= 60, "a tip of 60 characters at most");
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "About Language upgrade").length, 1, "its help mark");
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "About engine.delete_removed_files").length, 0, "the Library's key stays there");

  const toggle = page.find("Language upgrade", "button");
  assert.equal(toggle.getAttribute("aria-checked"), "true", "on");
  await page.click(toggle);
  await page.click(page.find("Apply · 1 change", "button"));
  const saved = calls.filter((call) => call.name === "settings_save" && !call.args.plan).map((call) => call.args.values);
  assert.deepEqual(saved, [{ [KEY]: false }]);
});
