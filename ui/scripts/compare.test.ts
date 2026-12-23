// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  NOT_CONNECTED,
  LATE,
  addressOf,
  comparedLines,
  emptyOf,
  filterOf,
  namedWords,
  openedJob,
  pairLines,
  planGroups,
  readLines,
  storageChange,
  theirHead,
  theirSides,
  theirWhy,
} from "../src/compare.ts";
import { inShadow } from "../src/nav.ts";
import type { BowerbirdLine, BowerbirdNothing, CompareRow, ShadowPlanOutput, TheirLine } from "../src/types.ts";
import { GRABBED_FROM_WORDS } from "../src/words.ts";
import { numbersIn } from "./numbers-in.ts";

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
  assert.equal(inShadow("shadow"), true);
  assert.equal(inShadow("active"), false, "/compare is not found in Active");
});

test("a count filters the rows, All clears it, and the address reads back the same", () => {
  const read = (address: string) => filterOf(new URL(address, "http://x").searchParams);
  assert.deepEqual(read("/compare?outcome=differed"), { outcome: "differed" });
  assert.deepEqual(read("/compare?outcome=missed"), { outcome: null }, "no old word");
  assert.equal(addressOf(read("/compare?differs=their_nothing")), "/compare", "#3080: an old differs filter shows All");
  assert.equal(addressOf(read("/compare?since=2026-12-07")), "/compare", "an old Since date too");
  for (const address of ["/compare", "/compare?outcome=matched"]) {
    assert.equal(addressOf(read(address)), address);
  }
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
  assert.match(namedWords({ ...line, named: "S03E01", named_differs: true }) ?? "", /S03E01/);
  assert.equal(namedWords({ ...line, named: "S02E13" }), undefined);
  assert.equal(namedWords(line), undefined);
});

test("a source not stored has no read line; one never answered is not Late", () => {
  const never = { read_at: null, read_to: null, late: false };
  assert.deepEqual(readLines({ sonarr: never, radarr: null }, Date.now()).map(({ source, late }) => [source, late]), [["Sonarr", false]]);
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

test("an empty list blames the connections only with neither stored and no filter set", () => {
  const all = { outcome: null };
  assert.equal(emptyOf({ sonarr: false, radarr: false }, all), "not_connected");
  assert.equal(emptyOf({ sonarr: true, radarr: false }, all), "no_rows");
  assert.equal(emptyOf({ sonarr: false, radarr: true }, all), "no_rows");
  assert.equal(emptyOf({ sonarr: false, radarr: false }, { outcome: "matched" }), "no_matches");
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

test("#1778: only the compared lines carry what differs", () => {
  const compared = comparedLines(ROWS.release);
  assert.equal(compared.bowerbird?.release, "Quiet.Harbor.S02.2160p-GRP", "the latest choice, not the replaced one");
  assert.equal(compared.theirs?.event, "grabbed");
  const matched = comparedLines(ROWS.matched);
  assert.equal(matched.theirs?.at, "2026-12-14T10:40:00Z", "their latest grab, not the import after it");
});

test("#1778: their why is what found the grab, and a score when not 0", () => {
  const line = theirs("2026-12-10T08:00:00Z");
  assert.deepEqual(theirWhy({ ...line, grabbed_from: "pick", score: 35 }), [GRABBED_FROM_WORDS.pick, "Score 35"]);
  assert.deepEqual(theirWhy({ ...line, grabbed_from: "feed", score: 0 }), [GRABBED_FROM_WORDS.feed]);
  assert.deepEqual(theirWhy(line), []);
});

// #2906.
test("a read line writes how far the history is read as a clock time", () => {
  const at = (day: number, hour: number, minute: number) => new Date(2026, 11, day, hour, minute).toISOString();
  const now = new Date(2026, 11, 15, 10, 34).getTime();
  const today = { read_at: at(15, 10, 30), read_to: at(15, 6, 30), late: false };
  assert.match(readLines({ sonarr: today, radarr: null }, now)[0].words, /\b06:30, 4 mins ago$/);
  const earlier = { ...today, read_to: at(12, 6, 30) };
  assert.match(readLines({ sonarr: earlier, radarr: null }, now)[0].words, /\b12 Dec 2026, 06:30, 4 mins ago$/);
});

// #3080.
test("Go Active groups each kind with its count and sizes, and the storage change nets out what is replaced", () => {
  const GB = 1_000_000_000;
  const choice = (kind: "missing" | "higher_level" | "same_level", name: string) => ({
    kind,
    job_id: `job_${name}`,
    title_id: `title_${name}`,
    name,
    year: 2024,
    parts: null,
    release: `${name}.2024.1080p-GRP`,
    bytes: 9 * GB,
    indexer_id: "tracker",
    replaced_bytes: 0,
  });
  const plan: ShadowPlanOutput = {
    choices: [choice("missing", "Open Field"), choice("higher_level", "Low Tide")],
    missing: { count: 2, bytes: 17 * GB, replaced_bytes: 0 },
    higher_level: { count: 1, bytes: 19 * GB, replaced_bytes: 4 * GB },
    same_level: { count: 0, bytes: 0, replaced_bytes: 0 },
    trackers: [],
  };
  assert.deepEqual(
    planGroups(plan).map(({ figures, choices }) => [figures.flatMap(numbersIn), choices.map((c) => c.name)]),
    [
      [["2", "17"], ["Open Field"]],
      [["1", "19", "4"], ["Low Tide"]],
    ],
  );
  assert.equal(storageChange(plan), 32 * GB);
});
