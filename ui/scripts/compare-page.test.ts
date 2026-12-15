// node --test scripts/
// #1472: the Compare page as drawn, with made-up answers.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import type { CompareListOutput } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Compare } = await load<{ Compare: ComponentType }>("pages/Compare.tsx");

const list = (warnings: number): CompareListOutput => ({
  connected: { radarr: true, sonarr: false },
  counts: { different: 0, missed: 0, missed_by: {}, ours: 0, same: 0 },
  items: [],
  next_offset: null,
  total: 0,
  warnings,
});

test("the link to Settings > Warnings names them Warnings, with the open count", async () => {
  const page = await mount(Compare, "/compare", { compare_list: list(2) });
  const link = page.find(/Warnings/, "a");
  assert.equal(words(link), "Warnings 2");
  assert.equal(link.getAttribute("href"), "/settings/warnings");
});
