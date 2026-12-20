// pnpm test
// #1472: the Compare page as drawn, with made-up answers.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import type { CompareListOutput, CompareReads, CompareRow, Comparison, Side } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Compare } = await load<{ Compare: ComponentType }>("pages/Compare.tsx");

const list = (warnings: number, reads: CompareReads = { radarr: null, sonarr: null }): CompareListOutput => ({
  connected: { radarr: true, sonarr: false },
  counts: {
    matched: 0,
    differed: 0,
    differed_by: { release: 0, quality: 0, hdr: 0, tracker: 0, size: 0, bowerbird_nothing: 0, their_nothing: 0 },
    bowerbird_nothing_by: {
      not_wanted: 0,
      not_matched: 0,
      not_listed: 0,
      refused: 0,
      ruled_out: 0,
      choosing: 0,
      not_seen: 0,
      not_seen_by: { takes: 0, turned_down: 0, other_title: 0, other_part: 0, size_unknown: 0, turned_down_by: [] },
    },
    their_nothing_by: { met: 0, not_met: 0, no_file: 0, not_read: 0, not_connected: 0 },
    choice_by: { missing: 0, higher_level: 0, same_level: 0, bytes: 0 },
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
  assert.equal(words(sonarr), "Sonarr read to 11:30, 4 min ago");
  const radarr = page.find("Radarr Late", "span");
  assert.equal(radarr.querySelector(".pill-trouble")?.textContent, "Late");
  assert.equal(sonarr.querySelector(".pill"), null);
});

test("#1774: a searched line reads would take, and their grab its Trackers lack reads Not seen", async () => {
  const at = new Date(Date.now() - 600_000).toISOString().replace(/\.\d{3}Z$/, "Z");
  const base = list(0);
  const searched: CompareListOutput = {
    ...base,
    counts: { ...base.counts, differed: 1, differed_by: { ...base.counts.differed_by, release: 1, quality: 1 } },
    total: 1,
    items: [
      {
        first: null,
        ids: { kind: "film", tmdb_id: 900001 },
        name: "Paper Lanterns",
        outcome: "differed",
        differs: ["release", "quality"],
        parts: null,
        title_id: "title_01",
        year: 2025,
        bowerbird: {
          lines: [
            {
              at,
              job_id: null,
              level: null,
              quality: "Blu-ray 2160p remux",
              hdr: null,
              indexer_id: null,
              kind: null,
              compared: [],
              bytes: null,
              release: "Paper.Lanterns.2025.2160p.REMUX-OURS",
            },
          ],
          nothing: null,
        },
        theirs: {
          lines: [
            {
              at,
              event: "grabbed",
              indexer: "Made-up Tracker",
              seen: false,
              named: null,
              named_differs: false,
              quality: "WEBDL-2160p",
              hdr: null,
              grabbed_from: null,
              score: null,
              bytes: null,
              release: "Paper.Lanterns.2025.2160p.WEB-DL-THEM",
              source: "radarr",
            },
          ],
          nothing: null,
        },
      },
    ],
  };
  const page = await mount(Compare, "/compare", { compare_list: searched });
  assert.equal(words(page.find(/^would take /, "span")), "would take Paper.Lanterns.2025.2160p.REMUX-OURS");
  assert.match(page.text(), /Made-up Tracker · Not seen · /);
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "Open").length, 0);
});

test("the link to Settings > Warnings names them Warnings, with the open count", async () => {
  const page = await mount(Compare, "/compare", { compare_list: list(2) });
  const link = page.find(/Warnings/, "a");
  assert.equal(words(link), "Warnings 2");
  assert.equal(link.getAttribute("href"), "/settings/warnings");
});

const hour = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();

const side = (level: number, resolution: "1080p" | "2160p", hdr: Side["hdr"], bytes: number, tracker: string): Side => ({
  level,
  resolution,
  source: "web_dl",
  hdr,
  bytes_per_hour: bytes,
  language: "original",
  beside_another: false,
  tracker,
});

/** #2488: a pack bettering three held episodes by a Level. */
const levelUp: Comparison = {
  reason: "level_up",
  better: true,
  decided: "level",
  held: { ...side(2, "1080p", "sdr", 6_100_000_000, "tracker-a"), bytes_per_hour_up_to: 6_400_000_000, target: { rate: "3GB/h", tolerance: "20%" } },
  release: { ...side(1, "2160p", "dolby_vision_hdr10", 10_100_000_000, "tracker-b"), target: { rate: "10GB/h", tolerance: "20%" } },
  parts: "S03E07–E09",
};

/** Only Bowerbird chose, a 2160p season over 1080p files. */
const alone: CompareRow = {
  first: null,
  ids: { kind: "episode", tvdb_id: 900001, season: 3, number: 1 },
  differs: ["their_nothing"],
  name: "Paper Lanterns",
  outcome: "differed",
  parts: "S03E01–E08",
  theirs: { lines: [], nothing: "not_met" },
  bowerbird: {
    lines: [
      {
        at: hour(1),
        job_id: "job_01",
        level: "level 1, 2160p",
        quality: "WEB-DL 2160p",
        hdr: "hdr10",
        indexer_id: "tracker",
        release: "Paper.Lanterns.S03.2160p.WEB-DL.HDR-GRP",
        kind: "higher_level",
        compared: [
          {
            reason: "level_up",
            better: true,
            decided: "level",
            held: side(2, "1080p", "sdr", 3_000_000_000, "tracker"),
            release: side(1, "2160p", "hdr10", 10_700_000_000, "tracker"),
            parts: "S03E01–E08",
          },
        ],
        bytes: 21_400_000_000,
      },
    ],
    nothing: null,
  },
  title_id: "title_01",
  year: 2025,
};

/** Both chose: another release and quality, on the same Tracker, of the same size. */
const differed: CompareRow = {
  first: { side: "sonarr", by: "12m" },
  ids: { kind: "episode", tvdb_id: 900002, season: 1, number: 2 },
  differs: ["release", "quality"],
  name: "Quiet Harbor",
  outcome: "differed",
  parts: "S01E02",
  theirs: {
    lines: [
      {
        at: hour(2),
        event: "grabbed",
        source: "sonarr",
        release: "Quiet.Harbor.S01E02.1080p.WEB-DL-OTHER",
        named: "S01E02",
        named_differs: false,
        quality: "WEBDL-1080p",
        hdr: null,
        indexer: "Tracker (Prowlarr)",
        grabbed_from: "feed",
        score: 35,
        bytes: 2_000_000_000,
      },
    ],
    nothing: null,
  },
  bowerbird: {
    lines: [
      { ...alone.bowerbird.lines[0], release: "Quiet.Harbor.S01E02.720p.WEB-DL-GRP", quality: "WEB-DL 720p", hdr: null, at: hour(6) },
      {
        ...alone.bowerbird.lines[0],
        release: "Quiet.Harbor.S01E02.2160p.WEB-DL-GRP",
        hdr: null,
        at: hour(1.8),
        bytes: 2_000_000_000,
      },
    ],
    nothing: null,
  },
  title_id: "title_02",
  year: 2024,
};

test("#1778: each side says what it chose and why, and only what differs is marked", async () => {
  const answer: CompareListOutput = {
    ...list(0),
    counts: {
      ...list(0).counts,
      differed: 2,
      differed_by: { ...list(0).counts.differed_by, release: 1, quality: 1, their_nothing: 1 },
      their_nothing_by: { ...list(0).counts.their_nothing_by, not_met: 1 },
      choice_by: { missing: 0, higher_level: 1, same_level: 0, bytes: 21_400_000_000 },
    },
    items: [alone, differed],
    total: 2,
  };
  const page = await mount(Compare, "/compare", { compare_list: answer });
  const why = [...page.find("Only Bowerbird", "div").children].map(words);
  assert.deepEqual(why, ["Only Bowerbird", "Cutoff not met 1", "Higher Level 1", "Size 21.4GB"]);
  const [first, second] = page.findAll((e) => e.classList.contains("compare-row") && !e.classList.contains("compare-heads"));
  // Their cell: nothing, and why; Bowerbird's: the Levels and Decide's own words, no click.
  assert.match(words(first), /Nothing · Cutoff not met/);
  assert.match(words(first), /Higher Level · level 1, 2160p · WEB-DL 2160p · HDR10 · tracker · 21.4GB/);
  assert.match(words(first), /level_up · Higher Level · S03E01–E08/);
  // #2532: the held Level comes from the comparison alone.
  assert.doesNotMatch(words(first.querySelector(".compare-detail")!), /level 2/i);
  assert.deepEqual([...first.querySelectorAll(".differs")].map(words), ["Nothing"]);
  assert.match(words(second), /WEBDL-1080p · Tracker \(Prowlarr\) · Feed · score 35 · 2GB/);
  assert.deepEqual(
    [...second.querySelectorAll(".differs")].map(words),
    ["Quiet.Harbor.S01E02.1080p.WEB-DL-OTHER", "WEBDL-1080p", "Quiet.Harbor.S01E02.2160p.WEB-DL-GRP", "WEB-DL 2160p"],
    "the Tracker and the size are the same: not marked",
  );
});

test("#1949: an HDR choice beside their SDR grab marks the HDR on both sides, not the quality", async () => {
  const hdr: CompareRow = {
    ...differed,
    differs: ["release", "hdr"],
    theirs: {
      lines: [{ ...differed.theirs.lines[0], release: "Quiet.Harbor.S01E02.2160p.WEB-DL-OTHER", quality: "WEBDL-2160p" }],
      nothing: null,
    },
    bowerbird: {
      lines: [
        {
          ...alone.bowerbird.lines[0],
          release: "Quiet.Harbor.S01E02.2160p.WEB-DL.DV-GRP",
          hdr: "dolby_vision",
          bytes: 2_000_000_000,
        },
      ],
      nothing: null,
    },
  };
  const answer: CompareListOutput = {
    ...list(0),
    counts: { ...list(0).counts, differed: 1, differed_by: { ...list(0).counts.differed_by, release: 1, hdr: 1 } },
    items: [hdr],
    total: 1,
  };
  const page = await mount(Compare, "/compare", { compare_list: answer });
  const [row] = page.findAll((e) => e.classList.contains("compare-row") && !e.classList.contains("compare-heads"));
  assert.match(words(row), /WEBDL-2160p · SDR · Tracker \(Prowlarr\)/);
  assert.match(words(row), /WEB-DL 2160p · Dolby Vision · tracker/);
  assert.deepEqual(
    [...row.querySelectorAll(".differs")].map(words),
    ["Quiet.Harbor.S01E02.2160p.WEB-DL-OTHER", "SDR", "Quiet.Harbor.S01E02.2160p.WEB-DL.DV-GRP", "Dolby Vision"],
  );
  assert.equal(page.find(/^HDR/, "button").textContent, "HDR1");
});

test("#2488: a comparison reads one line; opened, the held and Release columns with the deciding row marked", async () => {
  const pack: CompareRow = {
    ...alone,
    parts: "S03E07–E09",
    bowerbird: { ...alone.bowerbird, lines: [{ ...alone.bowerbird.lines[0], compared: [levelUp] }] },
  };
  const page = await mount(Compare, "/compare", { compare_list: { ...list(0), items: [pack], total: 1 } });
  const [comparison] = page.findAll((e) => e.classList.contains("comparison"));
  assert.equal(words(comparison.querySelector("summary")!), "level_up · Higher Level · S03E07–E09");
  assert.equal(comparison.querySelectorAll("summary").length, 1, "three episodes, one line");
  const rows = [...comparison.querySelectorAll("tbody tr")].map((row) => [...row.children].map(words));
  assert.deepEqual(rows, [
    ["Leveldecided", "Level 2, 1080p", "Level 1, 2160p"],
    ["Source", "WEB-DL", "WEB-DL"],
    ["HDR", "SDR", "Dolby Vision + HDR10"],
    ["GB/h", "6.1GB/h–6.4GB/htarget 3GB/h ±20%", "10.1GB/htarget 10GB/h ±20%"],
    ["Language", "original", "original"],
    ["Tracker", "tracker-a", "tracker-b"],
    ["Score", "unknown", "unknown"],
  ]);
  assert.deepEqual([...comparison.querySelectorAll("thead th")].map(words), ["", "Held", "Release"]);
  // #2999: the mark sits at the label, not in a cell of its own.
  assert.equal(words(comparison.querySelector("tr.decided th .decided-mark")!), "decided");
  assert.doesNotMatch(words(comparison), /\b(better|than|where|on disk)\b/, "no sentence");
});

// #2657, mutation: `Cell` without its parts: the score row reads the totals alone.
test("#2657: a comparison decided by score shows each side's total and its parts", async () => {
  const scored: Comparison = {
    ...levelUp,
    reason: "score_up",
    decided: "score",
    held: { ...side(1, "2160p", "sdr", 6_100_000_000, "tracker-a"), score: { total: 0, parts: [] } },
    release: { ...levelUp.release, score: { total: 250, parts: [{ point: "hdr", points: 200 }, { point: "dolby_vision", points: 50 }] } },
  };
  const pack: CompareRow = { ...alone, bowerbird: { ...alone.bowerbird, lines: [{ ...alone.bowerbird.lines[0], compared: [scored] }] } };
  const page = await mount(Compare, "/compare", { compare_list: { ...list(0), items: [pack], total: 1 } });
  const [comparison] = page.findAll((e) => e.classList.contains("comparison"));
  assert.equal(words(comparison.querySelector("summary")!), "score_up · Score up by at least the minimum increase · S03E07–E09");
  const row = [...comparison.querySelector("tr.decided")!.children].map(words);
  assert.deepEqual(row, ["Scoredecided", "0", "250hdr 200 · dolby_vision 50"]);
});

test("#2488: a row Bowerbird chose nothing on shows what is held", async () => {
  const nothing: CompareRow = {
    ...alone,
    differs: ["bowerbird_nothing"],
    theirs: differed.theirs,
    bowerbird: { lines: [], held: side(1, "2160p", "unread", 6_100_000_000, "tracker-a"), nothing: { cause: "not_wanted" } },
  };
  const page = await mount(Compare, "/compare", { compare_list: { ...list(0), items: [nothing], total: 1 } });
  const [held] = page.findAll((e) => e.classList.contains("comparison"));
  assert.equal(words(held.querySelector("summary")!), "Held: Level 1, 2160p");
  const rows = [...held.querySelectorAll("tbody tr")].map((row) => [...row.children].map(words));
  assert.deepEqual(rows[2], ["HDR", "unread"]);
});

test("#2543: the Bowerbird line names its Tracker, never by id", async () => {
  const named: CompareRow = { ...alone, bowerbird: { ...alone.bowerbird, lines: [{ ...alone.bowerbird.lines[0], indexer_id: "juniperbay" }] } };
  const page = await mount(Compare, "/compare", {
    compare_list: { ...list(0), items: [named], total: 1 },
    tracker_list: { trackers: [{ id: "juniperbay", name: "Juniper Bay" }] },
  });
  const [row] = page.findAll((e) => e.classList.contains("compare-row") && !e.classList.contains("compare-heads"));
  const line = row.querySelector(".compare-detail")!;
  assert.match(words(line), /HDR10 · Juniper Bay · 21.4GB/);
  assert.doesNotMatch(words(line), /juniperbay/);
});
