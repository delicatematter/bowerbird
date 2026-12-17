// pnpm test
// #2456: a Level bar's target number sits clear of its mark. #2457: a refused value in the Levels editor moves no input.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType, type ReactNode } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import type { Field, LevelSummary } from "../src/types.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { ProfileLevels } = await load<{ ProfileLevels: ComponentType<{ levels: LevelSummary[] }> }>("level-bar.tsx");
const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");
const { SettingsLayout } = await load<{ SettingsLayout: ComponentType<{ path: string; children: ReactNode }> }>("pages/Settings.tsx");

const level = (min: string, target: string, max: string) =>
  ({ resolution: "1080p", prefer_hdr: false, two_hours: { min, target, max, on_target_min: null, on_target_max: null } }) as unknown as LevelSummary;

/** Per labeled bar, how far its target number's box runs into its mark's; 0 or less is clear. */
const INTO_MARK = `[...document.querySelectorAll(".level-bar.labeled")].map((bar) =>
  Math.max(0, bar.querySelector(".level-label-target").getBoundingClientRect().bottom - bar.querySelector(".level-target").getBoundingClientRect().top))`;

// Mutation: `.level-bar.labeled` padding back to 17px: each number runs 3px into its mark.
test("a Level bar's target number is clear of its mark", { skip: noChrome }, async () => {
  await mount(() => createElement(ProfileLevels, { levels: [level("8GB", "18GB", "90GB"), level("2GB", "6GB", "20GB")] }), "/", {});
  const body = document.body.innerHTML;
  const seen = await measureAll<number[][]>([1440, 390].map((width) => ({ body, width, expression: INTO_MARK })));
  assert.deepEqual(seen, [
    [0, 0],
    [0, 0],
  ]);
});

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const rate = (key: string) => field(key, "rate", { nullable: true, expects: "a size per hour, like 1.8GB/h" });
const LEVELS = field("levels", "list", {
  required: true,
  item: field("", "group", { fields: [field("resolution", "choice", { required: true, choices: ["2160p", "1080p"] }), rate("min"), rate("max"), rate("target"), field("prefer_hdr", "switch")] }),
});
const ITEM = { levels: [{ resolution: "2160p", min: "4GB/h", target: "9GB/h", max: "45GB/h", prefer_hdr: true }, { resolution: "1080p", min: "1GB/h", target: "3GB/h", max: "10GB/h" }] };

/** The top of each value's control in the first Level's row, from the row's top. A narrow box puts the bar under
 * them, where a refusal above moves it down. */
const TOPS = `(() => {
  const row = document.querySelector(".level-rows tbody tr");
  return [...row.querySelectorAll("select, input:not([type=range]), button.switch")].map((control) => control.getBoundingClientRect().top - row.getBoundingClientRect().top);
})()`;

// Mutation: `vertical-align: top` dropped from the wide table's cells: at 1440 every control but min moves down.
test("a refused Levels value shows under its input and moves no control in its row", { skip: noChrome }, async () => {
  const page = await mount(
    () => createElement(SettingsLayout, { path: "/settings/profiles/made-up" }, createElement(ProfilePage, { id: "made-up" })),
    "/settings/profiles/made-up",
    {
      profile_list: { profiles: [], titles: {} },
      config_schema: { fields: { profile: [LEVELS] } },
      config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: ITEM }] }] },
      settings_save: { errors: [{ kind: "profile", id: "made-up", field: "levels.0.min", message: "a size per hour, like 1.8GB/h" }] },
    },
  );
  const before = document.body.innerHTML;
  await page.type(page.find<HTMLInputElement>("levels 1 min", "input"), "banana");
  await page.click(page.find("Save", "button"));
  assert.equal(page.find("A size per hour, like 1.8GB/h").className, "field-error");
  const refused = document.body.innerHTML;
  const widths = [1440, 1024];
  const seen = await measureAll<number[][]>(widths.flatMap((width) => [before, refused].map((body) => ({ body, width, expression: TOPS }))));
  widths.forEach((width, at) => assert.deepEqual(seen[2 * at + 1], seen[2 * at], `at ${width}`));
});
