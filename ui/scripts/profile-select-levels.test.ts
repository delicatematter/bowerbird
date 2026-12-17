// pnpm test
// #1851: the Profile select draws the chosen Profile's Levels as the Profiles page does, a bar each, in GB for a
// film's running time.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";

after(done);

const { ProfileSelect } = await load<{ ProfileSelect: ComponentType<{ value: string; onChange: () => void; minutes?: number | null }> }>(
  "profile-select.tsx",
);

const profile = {
  id: "made-up-4k",
  choose_after: "1h",
  description: null,
  item: {},
  origin: "added",
  tolerance: "20%",
  levels: [
    { resolution: "2160p", target: "9GB/h", prefer_hdr: true, two_hours: { min: "8GB", max: "90GB", target: "18GB" } },
    { resolution: "1080p", two_hours: { min: "1.8GB", max: "20GB", target: null } },
  ],
};

const select = (minutes?: number) =>
  mount(() => createElement(ProfileSelect, { value: "made-up-4k", onChange: () => {}, minutes }), "/", {
    profile_list: { profiles: [profile], new_want_profile_id: "made-up-4k", titles: {} },
  });

const lines = (page: Awaited<ReturnType<typeof select>>) => page.findAll((element) => element.classList.contains("level-line")).map(words);

// Mutation: `ProfileSelect` drawing the Profile's id where `ProfileLevels` was: this and the next test fail.
test("the chosen Profile's Levels are bars, one per Level, best first", async () => {
  const page = await select();
  assert.deepEqual(lines(page), ["2160pPrefer HDRtarget 9GB/hmin 4GB/hmax 45GB/h", "1080pmin 900MB/hmax 10GB/h"]);
  assert.equal(page.findAll((element) => element.dataset.mark === "range").length, 2);
});

test("for a film's running time the bars' numbers read in GB", async () => {
  const page = await select(151);
  assert.deepEqual(lines(page), ["2160pPrefer HDRtarget 22.7GBmin 10.1GBmax 113GB", "1080pmin 2.27GBmax 25.2GB"]);
});
