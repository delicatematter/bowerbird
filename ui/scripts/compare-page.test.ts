// node --test scripts/
// #1472: the Compare page as drawn, with made-up answers.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import type { CompareListOutput, CompareReads } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Compare } = await load<{ Compare: ComponentType }>("pages/Compare.tsx");

const list = (warnings: number, reads: CompareReads = { radarr: null, sonarr: null }): CompareListOutput => ({
  connected: { radarr: true, sonarr: false },
  counts: { different: 0, missed: 0, missed_by: {}, ours: 0, same: 0 },
  items: [],
  next_offset: null,
  reads,
  total: 0,
  warnings,
});

test("#1640: a source read four minutes ago says how far, one that stopped reads Late", async () => {
  const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
  const read: CompareReads = {
    sonarr: { read_at: ago(4), read_to: ago(30), late: false },
    radarr: { read_at: ago(120), read_to: ago(130), late: true },
  };
  const page = await mount(Compare, "/compare", { compare_list: list(0, read) });
  const sonarr = page.find(/^Sonarr read to/, "span");
  assert.match(words(sonarr), /^Sonarr read to \d\d:\d\d, 4 min ago$/);
  const radarr = page.find("Radarr Late", "span");
  assert.equal(radarr.querySelector(".pill-trouble")?.textContent, "Late");
  assert.equal(sonarr.querySelector(".pill"), null);
});

test("the link to Settings > Warnings names them Warnings, with the open count", async () => {
  const page = await mount(Compare, "/compare", { compare_list: list(2) });
  const link = page.find(/Warnings/, "a");
  assert.equal(words(link), "Warnings 2");
  assert.equal(link.getAttribute("href"), "/settings/warnings");
});
