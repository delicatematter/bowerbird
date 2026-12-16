// node --test scripts/
// #1472: the Compare page as drawn, with made-up answers.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import type { CompareListOutput, CompareReads, CompareRow } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Compare } = await load<{ Compare: ComponentType }>("pages/Compare.tsx");

const list = (warnings: number, reads: CompareReads = { radarr: null, sonarr: null }): CompareListOutput => ({
  connected: { radarr: true, sonarr: false },
  counts: {
    different: 0,
    missed: 0,
    missed_by: {},
    ours: 0,
    ours_by: { missing: 0, higher_level: 0, same_level: 0, met: 0, not_met: 0, no_file: 0, bytes: 0 },
    same: 0,
  },
  items: [],
  next_offset: null,
  reads,
  total: 0,
  warnings,
});

test("#1640: a source read four minutes ago says how far, one that stopped reads Late", async (t) => {
  // Local midday: a read just before midnight carries its date (#1894).
  t.mock.timers.enable({ apis: ["Date"], now: new Date(2026, 11, 15, 12, 0).getTime() });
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

test("#1774: a searched line reads would take, and their grab its Trackers lack reads Not seen", async () => {
  const at = new Date(Date.now() - 600_000).toISOString().replace(/\.\d{3}Z$/, "Z");
  const searched: CompareListOutput = {
    ...list(0),
    counts: { different: 1, missed: 0, missed_by: {}, ours: 0, same: 0 },
    total: 1,
    items: [
      {
        first: null,
        ids: { kind: "film", tmdb_id: 900001 },
        missed: null,
        name: "Paper Lanterns",
        outcome: "different",
        parts: null,
        title_id: "title_01",
        year: 2025,
        ours: [{ at, job_id: null, level: null, release: "Paper.Lanterns.2025.2160p.REMUX-OURS" }],
        theirs: [
          {
            at,
            event: "grabbed",
            indexer: "Made-up Tracker",
            seen: false,
            named: null,
            named_differs: false,
            quality: "WEBDL-2160p",
            release: "Paper.Lanterns.2025.2160p.WEB-DL-THEM",
            source: "radarr",
          },
        ],
      },
    ],
  } as CompareListOutput;
  const page = await mount(Compare, "/compare", { compare_list: searched });
  assert.equal(words(page.find(/OURS$/, "span")), "would take Paper.Lanterns.2025.2160p.REMUX-OURS");
  assert.match(page.text(), /Made-up Tracker · Not seen · /);
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "Open").length, 0);
});

test("the link to Settings > Warnings names them Warnings, with the open count", async () => {
  const page = await mount(Compare, "/compare", { compare_list: list(2) });
  const link = page.find(/Warnings/, "a");
  assert.equal(words(link), "Warnings 2");
  assert.equal(link.getAttribute("href"), "/settings/warnings");
});

test("#1772: an Ours row says what it replaces and their cutoff, and the counts head the rows", async () => {
  const row: CompareRow = {
    first: null,
    ids: { kind: "film", tmdb_id: 900001 },
    missed: null,
    their_cutoff: "not_met",
    name: "Paper Lanterns",
    ours: [
      {
        at: new Date(Date.now() - 3_600_000).toISOString(),
        job_id: "job_01",
        level: "level 1, 2160p",
        release: "Paper.Lanterns.2025.2160p.WEB-DL-GRP",
        kind: "higher_level",
        held_level: "level 2, 1080p",
        reason: "level 1, 2160p, better: level 1, 2160p is above level 2, 1080p on disk",
        bytes: 21_400_000_000,
      },
    ],
    outcome: "ours",
    parts: null,
    theirs: [],
    title_id: "title_01",
    year: 2025,
  };
  const answer: CompareListOutput = {
    ...list(0),
    counts: {
      ...list(0).counts,
      ours: 1,
      ours_by: { missing: 0, higher_level: 1, same_level: 0, met: 0, not_met: 1, no_file: 0, bytes: 21_400_000_000 },
    },
    items: [row],
    total: 1,
  };
  const page = await mount(Compare, "/compare", { compare_list: answer });
  const counts = [...page.find("Ours", "div").children].map(words);
  assert.deepEqual(counts, ["Higher level 1", "Cutoff not met 1", "Size 21.4GB"]);
  assert.match(words(page.find(/^Higher level\b.*→/, "span")), /^Higher level\W* · level 2, 1080p → level 1, 2160p · 21.4GB · /);
  assert.equal(words(page.find("Cutoff not met", "span")), "Cutoff not met");
});
