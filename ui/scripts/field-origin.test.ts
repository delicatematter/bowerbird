// node --test scripts/
// #2008: a Field says beside its key whether its value is the default, from the file, or locked.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");
type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

/** The Origin word beside `key`, if any. */
const originAt = (page: Page, key: string) => {
  const row = page.findAll((element) => element.dataset.key === key)[0];
  assert.ok(row, `nothing at ${key}`);
  const mark = row.querySelector(".field-key .origin-word");
  return mark ? words(mark) : undefined;
};

const CHOOSE_AFTER = field("choose_after", "span", { nullable: true, default: "1h", expects: "a length of time" });
const TOLERANCE = field("tolerance", "percent", { nullable: true, default: "10%", expects: "a percentage" });

test("a Config item's field at its default reads default, and a set one nothing", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up" }), "/settings/profiles/made-up", {
    profile_list: { profiles: [], titles: {} },
    config_schema: { fields: { profile: [CHOOSE_AFTER, TOLERANCE] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: { tolerance: "15%" } }] }] },
  });
  assert.equal(originAt(page, "choose_after"), "default");
  assert.equal(page.find<HTMLInputElement>("choose_after", "input").value, "1h", "the default as the value, not a placeholder");
  assert.equal(originAt(page, "tolerance"), undefined);
  await page.click(page.find("Reset tolerance to: 10%", "button"));
  assert.equal(originAt(page, "tolerance"), "default");
});

const SAVED = { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] };
const STALLED = field("downloads.replace_stalled_after", "span", { default: "1d", expects: "a length of time" });
const LISTEN = field("downloads.listen", "text", { locked: "Set by BOWERBIRD_DOWNLOADS__LISTEN" });

test("a setting saved into the file reads file, its input where it was", async () => {
  let origins: Record<string, string> = {};
  let stalled = "1d";
  const answers = {
    settings_get: () => ({ fields: [field("downloads", "group", { fields: [STALLED, LISTEN] })], values: { downloads: { replace_stalled_after: stalled, listen: "x" } }, origins }),
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
    settings_save: () => {
      stalled = "2d";
      origins = { "downloads.replace_stalled_after": "file /state/settings.yaml" };
      return SAVED;
    },
  };
  const open = () => mount(() => createElement(SettingsSubpage, { page: "downloads", user: {} as User, onChanged: () => {} }), "/settings/downloads", answers);
  const value = (page: Page) =>
    [...(page.findAll((element) => element.dataset.key === "downloads.replace_stalled_after")[0]?.querySelector(".field-value")?.children ?? [])].map(
      (child) => `${child.tagName}.${child.className}`,
    );
  const page = await open();
  assert.equal(originAt(page, "downloads.replace_stalled_after"), "default");
  assert.equal(originAt(page, "downloads.listen"), "locked");
  const before = value(page);
  await page.type(page.find<HTMLInputElement>("downloads.replace_stalled_after", "input"), "2d");
  await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Save")[0] as HTMLElement);
  // Read again as a reload does: a re-read after a save waits on a timer.
  const after = await open();
  assert.equal(originAt(after, "downloads.replace_stalled_after"), "file");
  assert.deepEqual(value(after), before, "the mark adds nothing beside the input");
});
