// pnpm test
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  GO_ACTIVE,
  NOT_CONNECTED,
  LATE,
  addressOf,
  choiceCounts,
  comparedLines,
  diffCounts,
  filterOf,
  namedWords,
  openedJob,
  pairLines,
  readLines,
  theirHead,
  theirNothingCounts,
  theirSides,
  theirWhy,
  verdictCounts,
} from "../src/compare.ts";
import { showsCompare } from "../src/nav.ts";
import type { BowerbirdLine, BowerbirdNothing, CompareCounts, CompareRow, CompareVerdict, TheirLine } from "../src/types.ts";
import { BOWERBIRD_NOTHING_WORDS, compareVerdictWords } from "../src/words.ts";
import { HINTS } from "../src/hints.ts";

const ours = (at: string, release = "Paper.Lanterns.2025.2160p.WEB-DL-GRP"): BowerbirdLine => ({
  at,
  job_id: `job_${at.slice(11, 13)}`,
  level: "level 1, 2160p",
  quality: "WEB-DL 2160p",
  hdr: null,
  indexer_id: "tracker",
  release,
  kind: "missing",
  compared: [],
  bytes: null,
});
const theirs = (at: string, event: TheirLine["event"] = "grabbed", source: TheirLine["source"] = "radarr"): TheirLine => ({
  at,
  event,
  indexer: "Made-up Tracker",
  seen: null,
  grabbed_from: null,
  score: null,
  bytes: null,
  named: null,
  named_differs: false,
  quality: "WEBDL-2160p",
  hdr: null,
  release: "Paper.Lanterns.2025.2160p.WEB-DL-GRP",
  source,
});
const row = (outcome: CompareRow["outcome"], more: Partial<CompareRow> = {}): CompareRow => ({
  first: null,
  ids: { kind: "film", tmdb_id: 900001 },
  differs: [],
  name: "Paper Lanterns",
  outcome,
  parts: null,
  theirs: { lines: [], nothing: null },
  bowerbird: { lines: [], nothing: null },
  title_id: "title_01",
  year: 2025,
  ...more,
});

/** One made-up row of each kind, as compare_list answers them. */
const ROWS = {
  matched: row("matched", {
    bowerbird: { lines: [ours("2026-12-14T10:02:00Z")], nothing: null },
    theirs: { lines: [theirs("2026-12-14T10:40:00Z"), theirs("2026-12-14T11:05:00Z", "imported")], nothing: null },
    first: { side: "bowerbird", by: "38m" },
  }),
  release: row("differed", {
    name: "Quiet Harbor",
    parts: "S02E01–E10",
    differs: ["release", "quality"],
    bowerbird: {
      lines: [ours("2026-12-13T22:14:00Z", "Quiet.Harbor.S02.1080p-GRP"), ours("2026-12-14T06:30:00Z", "Quiet.Harbor.S02.2160p-GRP")],
      nothing: null,
    },
    theirs: { lines: [theirs("2026-12-13T21:50:00Z", "grabbed", "sonarr")], nothing: null },
    first: { side: "sonarr", by: "24m" },
  }),
  bowerbirdNothing: row("differed", {
    differs: ["bowerbird_nothing"],
    theirs: { lines: [theirs("2026-12-12T03:10:00Z")], nothing: null },
    bowerbird: {
      lines: [],
      nothing: {
        cause: "ruled_out",
        by: { kind: "job", job_id: "job_07" },
        judged_at: "2026-12-12T03:00:00Z",
        reason: "below the Profile's lowest Level",
        beaten_by: null,
      },
    },
  }),
  theirNothing: row("differed", {
    differs: ["their_nothing"],
    bowerbird: { lines: [ours("2026-12-11T19:00:00Z")], nothing: null },
    theirs: { lines: [], nothing: "met" },
  }),
};

test("in Shadow the header shows Compare and not Activity; in Active the reverse", () => {
  assert.equal(showsCompare("shadow"), true);
  assert.equal(showsCompare("active"), false, "/compare is not found in Active");
});

test("every question mark says it in at most 60 characters", () => {
  for (const help of Object.entries(HINTS).flatMap(([id, text]) => (id.startsWith("compare.") ? [text] : []))) {
    assert.ok(help.length > 0 && help.length <= 60, help);
  }
});

test("a count filters the rows, All clears it, and the address reads back the same", () => {
  const read = (address: string) => filterOf(new URL(address, "http://x").searchParams);
  assert.deepEqual(read("/compare?outcome=differed"), { since: null, outcome: "differed", differs: null });
  assert.deepEqual(read("/compare?outcome=missed&differs=ours"), { since: null, outcome: null, differs: null }, "no old word");
  assert.equal(addressOf({ ...read("/compare?outcome=matched&since=2026-12-07"), outcome: null }), "/compare?since=2026-12-07");
  for (const address of ["/compare", "/compare?differs=their_nothing", "/compare?since=2026-12-07&outcome=matched"]) {
    assert.equal(addressOf(read(address)), address);
  }
  assert.equal(read("/compare?since=7%20Dec").since, null, "only a day is a since");
});

test("a pick and a grab within an hour share a line; later lines stand alone", () => {
  const same = pairLines(ROWS.matched.theirs.lines, ROWS.matched.bowerbird.lines);
  assert.deepEqual(
    same.map((pair) => [pair.bowerbird?.at ?? null, pair.theirs?.event ?? null]),
    [
      ["2026-12-14T10:02:00Z", "grabbed"],
      [null, "imported"],
    ],
  );
  const different = pairLines(ROWS.release.theirs.lines, ROWS.release.bowerbird.lines);
  assert.deepEqual(
    different.map((pair) => [pair.bowerbird?.release ?? null, pair.theirs?.source ?? null]),
    [
      ["Quiet.Harbor.S02.1080p-GRP", "sonarr"],
      ["Quiet.Harbor.S02.2160p-GRP", null],
    ],
  );
  const apart = pairLines([theirs("2026-12-14T11:00:01Z")], [ours("2026-12-14T10:00:00Z")]);
  assert.deepEqual(
    apart.map((pair) => [!!pair.bowerbird, !!pair.theirs]),
    [
      [true, false],
      [false, true],
    ],
    "an hour and a second apart: two lines, oldest first",
  );
  assert.deepEqual(pairLines([], ROWS.theirNothing.bowerbird.lines).length, 1);
  assert.deepEqual(pairLines(ROWS.bowerbirdNothing.theirs.lines, []).length, 1);
});

test("a line whose name gives another episode says which; an agreeing name says nothing", () => {
  const line = theirs("2026-12-10T08:00:00Z");
  assert.equal(namedWords({ ...line, named: "S03E01", named_differs: true }), "named S03E01");
  assert.equal(namedWords({ ...line, named: "S02E13" }), undefined);
  assert.equal(namedWords(line), undefined);
});

test("a source not stored has no read line; one never answered reads Not read", () => {
  const never = { read_at: null, read_to: null, late: false };
  assert.deepEqual(readLines({ sonarr: never, radarr: null }, Date.now()), [
    { source: "Sonarr", words: "Not read", late: false },
  ]);
  const late = { ...never, read_to: "2026-12-10T08:00:00Z", late: true };
  assert.equal(readLines({ sonarr: null, radarr: late }, Date.now())[0].words, LATE);
});

test("a read the server served on time turns Late on the page's clock after two polls", () => {
  const now = Date.parse("2026-12-15T08:00:00Z");
  const read = { read_at: "2026-12-15T07:29:00Z", read_to: "2026-12-15T07:00:00Z", late: false };
  assert.deepEqual(readLines({ sonarr: read, radarr: null }, now), [{ source: "Sonarr", words: LATE, late: true }]);
  const fresh = { ...read, read_at: "2026-12-15T07:31:00Z" };
  assert.equal(readLines({ sonarr: fresh, radarr: null }, now)[0].late, false);
});

test("with no source stored the right side reads Not connected", () => {
  assert.equal(theirHead({ sonarr: false, radarr: false }), NOT_CONNECTED);
  assert.equal(theirHead({ sonarr: true, radarr: true }), "Sonarr · Radarr");
  assert.equal(theirHead({ sonarr: false, radarr: true }), "Radarr");
  assert.equal(theirSides(ROWS.release), "Sonarr");
  assert.equal(theirSides(ROWS.theirNothing), "");
});

test("every cause of Bowerbird's nothing has a word and a question mark", () => {
  const causes: BowerbirdNothing["cause"][] = [
    "not_wanted",
    "not_matched",
    "not_listed",
    "refused",
    "ruled_out",
    "choosing",
    "same_as_their_file",
    "not_seen",
  ];
  assert.deepEqual(
    causes.map((cause) => BOWERBIRD_NOTHING_WORDS[cause]),
    ["Not wanted", "Not matched", "Not listed", "Refused", "Ruled out", "Choosing", "Same file", "Not seen"],
  );
  assert.deepEqual(
    Object.keys(HINTS).flatMap((id) => (id.startsWith("compare.nothing.") ? [id.slice("compare.nothing.".length)] : [])).sort(),
    [...causes].sort(),
  );
});

test("a Not seen verdict is a word, with the Level, the reason or the episode named behind it", () => {
  const verdicts: CompareVerdict[] = [
    { verdict: "takes", level: "level 1, 1080p, on target" },
    { verdict: "turned_down", by: "languages", level: "level 1, 1080p", reason: "turned down: Korean audio, not in languages" },
    { verdict: "other_title", reason: 'names "Copper Bridge", not "Iron Bridge"' },
    { verdict: "other_part", named: "S02E05" },
    { verdict: "size_unknown" },
  ];
  assert.deepEqual(
    verdicts.map(compareVerdictWords),
    [
      { word: "Takes", help: "level 1, 1080p, on target" },
      { word: "Turned down", help: "turned down: Korean audio, not in languages" },
      { word: "Other Title", help: 'names "Copper Bridge", not "Iron Bridge"' },
      { word: "Other episode", help: "named S02E05" },
      { word: "Size unknown", help: undefined },
    ],
  );
});

test("the Not seen counts name what turned each down", () => {
  const turned_down_by = [
    { by: "level", words: "Outside the Profile", count: 2 },
    { by: "upgrade", words: "Not better", count: 1 },
  ];
  const counts = { takes: 4, turned_down: 3, other_title: 1, other_part: 0, size_unknown: 2, turned_down_by };
  assert.deepEqual(verdictCounts(counts), [
    { word: "Takes", count: 4 },
    { word: "Turned down", count: 3, help: "Outside the Profile 2 · Not better 1" },
    { word: "Other Title", count: 1 },
    { word: "Other episode", count: 0 },
    { word: "Size unknown", count: 2 },
  ]);
  assert.equal(verdictCounts({ ...counts, turned_down: 0, turned_down_by: [] })[1].help, undefined);
});

test("opening a row shows the Job behind Bowerbird's nothing, else behind its latest pick", () => {
  assert.equal(openedJob(ROWS.bowerbirdNothing), "job_07");
  assert.equal(openedJob(ROWS.release), "job_06");
  assert.equal(openedJob(ROWS.theirNothing), "job_19");
  const same = { lines: [], nothing: { cause: "same_as_their_file", job_id: "job_23" } } as const;
  assert.equal(openedJob(row("matched", { bowerbird: same, theirs: ROWS.bowerbirdNothing.theirs })), "job_23");
  const unseen = { lines: [], nothing: { cause: "not_seen", verdict: null } } as const;
  assert.equal(openedJob(row("differed", { bowerbird: unseen, theirs: ROWS.bowerbirdNothing.theirs })), undefined);
  const feed: BowerbirdNothing = {
    cause: "ruled_out",
    by: { kind: "feed", indexer_id: "tracker", seen_at: "2026-12-12T02:00:00Z" },
    judged_at: "2026-12-14T09:00:00Z",
    reason: null,
    beaten_by: null,
  };
  const ruled = { lines: [], nothing: feed };
  assert.equal(openedJob(row("differed", { bowerbird: ruled, theirs: ROWS.bowerbirdNothing.theirs })), undefined);
  const searched: BowerbirdLine = { ...ours("2026-12-14T10:40:00Z"), job_id: null };
  const alone = { lines: [searched], nothing: null };
  assert.equal(openedJob(row("differed", { bowerbird: alone, theirs: ROWS.bowerbirdNothing.theirs })), undefined);
  const both = { lines: [ours("2026-12-14T06:00:00Z"), searched], nothing: null };
  assert.equal(openedJob(row("differed", { bowerbird: both })), "job_06");
});

test("Go Active lands on serve.mode, on the Settings page that holds it", () => {
  const url = new URL(GO_ACTIVE, "http://x");
  assert.equal(url.searchParams.get("key"), "serve.mode");
  const page = url.pathname.replace("/settings/", "");
  const homes = JSON.parse(readFileSync(new URL("../src/settings-homes.json", import.meta.url), "utf8"));
  assert.ok(homes[page].settings.includes("serve"), page);
});

test("#1772: the counts of Bowerbird's lone choices leave out each kind and word with none, and sum the bytes", () => {
  const by = { missing: 3, higher_level: 2, same_level: 0, bytes: 38_000_000_000 };
  assert.deepEqual(
    choiceCounts(by).map(({ label, count }) => `${label} ${count}`),
    ["Missing 3", "Higher Level 2", "Size 38GB"],
  );
  assert.deepEqual(choiceCounts({ ...by, missing: 0, higher_level: 0, bytes: 0 }), []);
  const words = { met: 1, not_met: 2, no_file: 4, not_read: 0, not_connected: 0 };
  assert.deepEqual(
    theirNothingCounts(words).map(({ label, count }) => `${label} ${count}`),
    ["Cutoff met 1", "Cutoff not met 2", "No file 4"],
  );
});

test("#1778: what differs is a filter each, none left out, and only the compared lines carry it", () => {
  const counts = {
    differed_by: { release: 2, quality: 1, hdr: 0, tracker: 0, size: 0, bowerbird_nothing: 1, their_nothing: 1 },
  } as CompareCounts;
  assert.deepEqual(
    diffCounts(counts).map(({ label, count }) => `${label} ${count}`),
    ["Release 2", "Quality 1", "HDR 0", "Tracker 0", "Size 0", "Only theirs 1", "Only Bowerbird 1"],
  );
  const compared = comparedLines(ROWS.release);
  assert.equal(compared.bowerbird?.release, "Quiet.Harbor.S02.2160p-GRP", "the latest choice, not the replaced one");
  assert.equal(compared.theirs?.event, "grabbed");
  const matched = comparedLines(ROWS.matched);
  assert.equal(matched.theirs?.at, "2026-12-14T10:40:00Z", "their latest grab, not the import after it");
});

test("#1778: their why is what found the grab, and a score when not 0", () => {
  const line = theirs("2026-12-10T08:00:00Z");
  assert.deepEqual(theirWhy({ ...line, grabbed_from: "pick", score: 35 }), ["Pick", "score 35"]);
  assert.deepEqual(theirWhy({ ...line, grabbed_from: "feed", score: 0 }), ["Feed"]);
  assert.deepEqual(theirWhy(line), []);
});

// #2906. Mutation: `read to` written through `momentLabel`: the words read "4 h ago".
test("a read line writes how far the history is read as a clock time", () => {
  const at = (day: number, hour: number, minute: number) => new Date(2026, 11, day, hour, minute).toISOString();
  const now = new Date(2026, 11, 15, 10, 34).getTime();
  const today = { read_at: at(15, 10, 30), read_to: at(15, 6, 30), late: false };
  assert.equal(readLines({ sonarr: today, radarr: null }, now)[0].words, "read to 06:30, 4 min ago");
  const earlier = { ...today, read_to: at(12, 6, 30) };
  assert.equal(readLines({ sonarr: earlier, radarr: null }, now)[0].words, "read to 12 Dec 2026, 06:30, 4 min ago");
});
