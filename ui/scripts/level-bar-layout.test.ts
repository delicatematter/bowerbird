// pnpm test
// #2456: a Level bar's target number sits clear of its mark.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import type { LevelSummary } from "../src/types.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { ProfileLevels } = await load<{ ProfileLevels: ComponentType<{ levels: LevelSummary[] }> }>("level-bar.tsx");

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
