// node --test scripts/
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  GO_ACTIVE,
  NOT_CONNECTED,
  LATE,
  addressOf,
  filterOf,
  namedWords,
  openedJob,
  oursCounts,
  oursLevels,
  pairLines,
  readLines,
  theirHead,
  theirSides,
  verdictCounts,
} from "../src/compare.ts";
import { showsCompare } from "../src/nav.ts";
import type { CompareMissCause, CompareRow, CompareVerdict, OurLine, TheirLine } from "../src/types.ts";
import {
  COMPARE_OUTCOME_HELP,
  COMPARE_MISS_HELP,
  COMPARE_MISS_WORDS,
  compareMissWords,
  compareVerdictWords,
} from "../src/words.ts";

const ours = (at: string, release = "Paper.Lanterns.2025.2160p.WEB-DL-GRP"): OurLine => ({
  at,
  job_id: `job_${at.slice(11, 13)}`,
  level: "level 1, 2160p",
  release,
  kind: "missing",
  held_level: null,
  reason: null,
  bytes: null,
});
const theirs = (at: string, event: TheirLine["event"] = "grabbed", source: TheirLine["source"] = "radarr"): TheirLine => ({
  at,
  event,
  indexer: "Made-up Tracker",
  seen: null,
  named: null,
  named_differs: false,
  quality: "WEBDL-2160p",
  release: "Paper.Lanterns.2025.2160p.WEB-DL-GRP",
  source,
});
const row = (outcome: CompareRow["outcome"], more: Partial<CompareRow> = {}): CompareRow => ({
  first: null,
  ids: { kind: "film", tmdb_id: 900001 },
  missed: null,
  their_cutoff: null,
  name: "Paper Lanterns",
  ours: [],
  outcome,
  parts: null,
  theirs: [],
  title_id: "title_01",
  year: 2025,
  ...more,
});

/** One made-up row for every word, as compare_list answers them. */
const ROWS: Record<CompareRow["outcome"], CompareRow> = {
  same: row("same", {
    ours: [ours("2026-12-14T10:02:00Z")],
    theirs: [theirs("2026-12-14T10:40:00Z"), theirs("2026-12-14T11:05:00Z", "imported")],
    first: { side: "bowerbird", by: "38m" },
  }),
  different: row("different", {
    name: "Quiet Harbor",
    parts: "S02E01–E10",
    ours: [ours("2026-12-13T22:14:00Z", "Quiet.Harbor.S02.1080p-GRP"), ours("2026-12-14T06:30:00Z", "Quiet.Harbor.S02.2160p-GRP")],
    theirs: [theirs("2026-12-13T21:50:00Z", "grabbed", "sonarr")],
    first: { side: "sonarr", by: "24m" },
  }),
  missed: row("missed", {
    theirs: [theirs("2026-12-12T03:10:00Z")],
    missed: {
      cause: "ruled_out",
      by: { kind: "job", job_id: "job_07" },
      judged_at: "2026-12-12T03:00:00Z",
      reason: "below the Profile's lowest Level",
      beaten_by: null,
    },
  }),
  ours: row("ours", { ours: [ours("2026-12-11T19:00:00Z")] }),
};

test("in Shadow the header shows Compare and not Activity; in Active the reverse", () => {
  assert.equal(showsCompare("shadow"), true);
  assert.equal(showsCompare("active"), false, "/compare is not found in Active");
});

test("every question mark says it in at most 60 characters", () => {
  for (const help of [...Object.values(COMPARE_OUTCOME_HELP), ...Object.values(COMPARE_MISS_HELP)]) {
    assert.ok(help.length > 0 && help.length <= 60, help);
  }
});

test("a count filters the rows, All clears it, and the address reads back the same", () => {
  const read = (address: string) => filterOf(new URL(address, "http://x").searchParams);
  assert.deepEqual(read("/compare?outcome=missed"), { since: null, outcome: "missed" });
  assert.deepEqual(read("/compare?outcome=nonsense"), { since: null, outcome: null });
  assert.equal(addressOf({ ...read("/compare?outcome=missed&since=2026-12-07"), outcome: null }), "/compare?since=2026-12-07");
  for (const address of ["/compare", "/compare?outcome=ours", "/compare?since=2026-12-07&outcome=same"]) {
    assert.equal(addressOf(read(address)), address);
  }
  assert.equal(read("/compare?since=7%20Dec").since, null, "only a day is a since");
});

test("a pick and a grab within an hour share a line; later lines stand alone", () => {
  const same = pairLines(ROWS.same.ours, ROWS.same.theirs);
  assert.deepEqual(
    same.map((pair) => [pair.ours?.at ?? null, pair.theirs?.event ?? null]),
    [
      ["2026-12-14T10:02:00Z", "grabbed"],
      [null, "imported"],
    ],
  );
  const different = pairLines(ROWS.different.ours, ROWS.different.theirs);
  assert.deepEqual(
    different.map((pair) => [pair.ours?.release ?? null, pair.theirs?.source ?? null]),
    [
      ["Quiet.Harbor.S02.1080p-GRP", "sonarr"],
      ["Quiet.Harbor.S02.2160p-GRP", null],
    ],
  );
  const apart = pairLines([ours("2026-12-14T10:00:00Z")], [theirs("2026-12-14T11:00:01Z")]);
  assert.deepEqual(
    apart.map((pair) => [!!pair.ours, !!pair.theirs]),
    [
      [true, false],
      [false, true],
    ],
    "an hour and a second apart: two lines, oldest first",
  );
  assert.deepEqual(pairLines(ROWS.ours.ours, []).length, 1);
  assert.deepEqual(pairLines([], ROWS.missed.theirs).length, 1);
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
  assert.equal(theirSides(ROWS.different), "Sonarr");
  assert.equal(theirSides(ROWS.ours), "");
});

test("Missed says its cause in a word, the Rule's reason behind the question mark", () => {
  const causes: CompareMissCause[] = [
    { cause: "not_wanted" },
    { cause: "not_matched" },
    { cause: "not_listed" },
    { cause: "refused" },
    { cause: "ruled_out", by: { kind: "job", job_id: "job_07" }, judged_at: "2026-12-12T03:00:00Z", reason: null, beaten_by: "Other.Release-GRP" },
    { cause: "choosing", job_id: "job_08" },
    { cause: "not_seen", verdict: null },
  ];
  assert.deepEqual(
    causes.map((cause) => compareMissWords(cause).word),
    ["Not wanted", "Not matched", "Not listed", "Refused", "Ruled out", "Choosing", "Not seen"],
  );
  for (const cause of causes) assert.equal(compareMissWords(cause).help, COMPARE_MISS_HELP[cause.cause]);
  assert.equal(compareMissWords(ROWS.missed.missed as CompareMissCause).help, "below the Profile's lowest Level");
  assert.equal(Object.keys(COMPARE_MISS_WORDS).length, causes.length);
});

test("a Not seen verdict is a word, with the Level, the reason or the episode named behind it", () => {
  const verdicts: CompareVerdict[] = [
    { verdict: "takes", level: "level 1, 1080p, on target" },
    { verdict: "turned_down", by: "languages", level: "level 1, 1080p", reason: "turned down: Korean audio, not in languages" },
    { verdict: "other_title", reason: 'names "Copper Bridge", not "Iron Bridge"' },
    { verdict: "other_part", named: "S02E05" },
  ];
  assert.deepEqual(
    verdicts.map(compareVerdictWords),
    [
      { word: "Takes", help: "level 1, 1080p, on target" },
      { word: "Turned down", help: "turned down: Korean audio, not in languages" },
      { word: "Other title", help: 'names "Copper Bridge", not "Iron Bridge"' },
      { word: "Other episode", help: "named S02E05" },
    ],
  );
});

test("the Not seen counts name what turned each down", () => {
  const counts = { takes: 4, turned_down: 3, other_title: 1, other_part: 0, turned_down_by: { level: 2, upgrade: 1 } };
  assert.deepEqual(verdictCounts(counts), [
    { word: "Takes", count: 4 },
    { word: "Turned down", count: 3, help: "level 2 · upgrade 1" },
    { word: "Other title", count: 1 },
    { word: "Other episode", count: 0 },
  ]);
  assert.equal(verdictCounts({ ...counts, turned_down: 0, turned_down_by: {} })[1].help, undefined);
});

test("opening a row shows the Job behind a miss's cause, else behind the latest pick", () => {
  assert.equal(openedJob(ROWS.missed), "job_07");
  assert.equal(openedJob(ROWS.different), "job_06");
  assert.equal(openedJob(ROWS.ours), "job_19");
  assert.equal(openedJob(row("missed", { missed: { cause: "not_seen", verdict: null }, theirs: ROWS.missed.theirs })), undefined);
  const feed: CompareMissCause = {
    cause: "ruled_out",
    by: { kind: "feed", indexer_id: "tracker", seen_at: "2026-12-12T02:00:00Z" },
    judged_at: "2026-12-14T09:00:00Z",
    reason: null,
    beaten_by: null,
  };
  assert.equal(openedJob(row("missed", { missed: feed, theirs: ROWS.missed.theirs })), undefined);
  const searched: OurLine = { ...ours("2026-12-14T10:40:00Z"), job_id: null };
  assert.equal(openedJob(row("different", { ours: [searched], theirs: ROWS.missed.theirs })), undefined);
  assert.equal(openedJob(row("different", { ours: [ours("2026-12-14T06:00:00Z"), searched] })), "job_06");
});

test("Go Active lands on serve.mode, on the Settings page that holds it", () => {
  const url = new URL(GO_ACTIVE, "http://x");
  assert.equal(url.searchParams.get("key"), "serve.mode");
  const page = url.pathname.replace("/settings/", "");
  const homes = JSON.parse(readFileSync(new URL("../src/settings-homes.json", import.meta.url), "utf8"));
  assert.ok(homes[page].settings.includes("serve"), page);
});

test("#1772: a choice over a held file names both Levels; one that fills a missing film names its own", () => {
  const upgrade = { ...ours("2026-12-14T10:02:00Z"), kind: "higher_level" as const, held_level: "level 2, 1080p" };
  assert.equal(oursLevels(upgrade), "level 2, 1080p → level 1, 2160p");
  assert.equal(oursLevels(ours("2026-12-14T10:02:00Z")), "level 1, 2160p");
  assert.equal(oursLevels({ ...ours("2026-12-14T10:02:00Z"), level: null }), undefined);
});

test("#1772: the Ours counts leave out each kind and word with none, and sum the bytes", () => {
  const by = { missing: 3, higher_level: 2, same_level: 0, met: 1, not_met: 0, no_file: 4, bytes: 38_000_000_000 };
  assert.deepEqual(
    oursCounts(by).map(({ label, count }) => `${label} ${count}`),
    ["Missing 3", "Higher level 2", "Cutoff met 1", "No file 4", "Size 38GB"],
  );
  assert.deepEqual(oursCounts({ ...by, missing: 0, higher_level: 0, met: 0, no_file: 0, bytes: 0 }), []);
});
