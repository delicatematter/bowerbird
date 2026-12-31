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
  namedBefore,
  namedWords,
  openedJob,
  pairLines,
  readLines,
  rivalOf,
  stacked,
  theirHead,
  theirQuality,
  theirSides,
  theirWhy,
} from "../src/compare.ts";
import { inShadow } from "../src/nav.ts";
import type { BowerbirdLine, BowerbirdNothing, CompareRow, Facts, TheirLine } from "../src/types.ts";
import { GRABBED_FROM_WORDS, rivalWords } from "../src/words.ts";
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
  facts: null,
  why: null,
  theirs: null,
  bytes: null,
});
const theirs = (at: string, event: TheirLine["event"] = "grabbed", source: TheirLine["source"] = "radarr"): TheirLine => ({
  at,
  event,
  indexer: "Made-up tracker",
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
        reason: "below the profile's lowest level",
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

test("in shadow the header shows Compare and not Activity; in active the reverse", () => {
  assert.equal(inShadow("shadow"), true);
  assert.equal(inShadow("active"), false, "/compare is not found in active");
});

test("a count filters the rows, All clears it, and the address reads back the same", () => {
  const read = (address: string) => filterOf(new URL(address, "http://x").searchParams);
  assert.deepEqual(read("/compare?outcome=differed"), { outcome: "differed" });
  assert.deepEqual(read("/compare?outcome=missed"), { outcome: null }, "no old word");
  assert.equal(addressOf(read("/compare?differs=their_nothing")), "/compare", "an old differs filter shows All");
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

test("a search shares the line of the grab it answers, however late it ran", () => {
  const searched = { ...ours("2026-12-14T14:00:00Z"), job_id: null };
  const pairs = pairLines([theirs("2026-12-14T08:00:00Z"), theirs("2026-12-14T11:00:00Z"), theirs("2026-12-14T15:00:00Z")], [searched]);
  assert.deepEqual(
    pairs.map((pair) => [pair.bowerbird?.at ?? null, pair.theirs?.at]),
    [
      [null, "2026-12-14T08:00:00Z"],
      ["2026-12-14T14:00:00Z", "2026-12-14T11:00:00Z"],
      [null, "2026-12-14T15:00:00Z"],
    ],
  );
});

test("their lines that follow each other stand together, and one after a choice of Bowerbird's does not", () => {
  const [grab, imported, later] = [theirs("2026-12-14T10:00:00Z"), theirs("2026-12-14T12:00:00Z", "imported"), theirs("2026-12-15T10:00:00Z")];
  const slots = stacked(pairLines([grab, imported, later], [ours("2026-12-14T10:10:00Z"), ours("2026-12-14T18:00:00Z")]));
  assert.deepEqual(
    slots.map((slot) => [slot.theirs.map((line) => line.at), slot.bowerbird?.at]),
    [
      [[grab.at, imported.at], "2026-12-14T10:10:00Z"],
      [[], "2026-12-14T18:00:00Z"],
      [[later.at], undefined],
    ],
  );
});

test("an import names its release only where no grab before it did", () => {
  const grab = theirs("2026-12-14T10:00:00Z");
  const imported = { ...theirs("2026-12-14T11:00:00Z", "imported"), release: "Paper Lanterns 2025 2160p WEB-DL-GRP" };
  assert.equal(namedBefore(imported, [grab, imported]), true);
  assert.equal(namedBefore({ ...imported, release: "Paper.Lanterns.2025.1080p" }, [grab]), false);
  assert.equal(namedBefore(imported, [imported]), false);
  assert.equal(namedBefore(imported, [{ ...grab, at: "2026-12-14T12:00:00Z" }]), false, "a later grab");
  assert.equal(namedBefore(grab, [grab]), false);
});

test("their quality reads as Bowerbird writes it; a name it does not know stays", () => {
  const read = ["WEBDL-2160p", "WEBRip-1080p", "Bluray-1080p", "Bluray-2160p Remux", "Remux-2160p", "HDTV-720p", "DVD", "My own"].map(theirQuality);
  assert.deepEqual(read, ["WEB-DL 2160p", "WEBRip 1080p", "Blu-ray 1080p", "Blu-ray 2160p remux", "Blu-ray 2160p remux", "TV 720p", "DVD", "My own"]);
});

test("a choice is set beside their release only where what decided is known", () => {
  const facts: Facts = { level: 1, resolution: "2160p", source: "web_dl", hdr: "sdr", language: "original", bytes_per_hour: 7_000_000_000, score: { total: 1290, parts: [] } };
  const their = { ...facts, bytes_per_hour: 16_000_000_000, score: { total: 525, parts: [] } };
  const line = ours("2026-12-14T10:00:00Z");
  const beside = (judged: BowerbirdLine["theirs"]) => rivalOf({ ...line, theirs: judged }, theirs("2026-12-14T10:00:00Z"));
  const rival = beside({ ruled_out: null, decided_by: "score", facts: their });
  assert.equal(rival?.name, "Radarr");
  assert.match(rival && rivalWords(facts, rival), /525 → 1290$/);
  assert.equal(beside({ ruled_out: null, decided_by: null, facts: their }), undefined);
  assert.equal(beside({ ruled_out: "too few seeders", decided_by: null, facts: their }), undefined);
  assert.equal(beside(null), undefined);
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

test("opening a row shows the job behind Bowerbird's nothing, else behind its latest pick", () => {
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

test("only the compared lines carry what differs", () => {
  const compared = comparedLines(ROWS.release);
  assert.equal(compared.bowerbird?.release, "Quiet.Harbor.S02.2160p-GRP", "the latest choice, not the replaced one");
  assert.equal(compared.theirs?.event, "grabbed");
  const matched = comparedLines(ROWS.matched);
  assert.equal(matched.theirs?.at, "2026-12-14T10:40:00Z", "their latest grab, not the import after it");
});

test("their why is what found the grab, and a score when not 0", () => {
  const line = theirs("2026-12-10T08:00:00Z");
  assert.deepEqual(theirWhy({ ...line, grabbed_from: "pick", score: 35 }), [GRABBED_FROM_WORDS.pick, "Score 35"]);
  assert.deepEqual(theirWhy({ ...line, grabbed_from: "feed", score: 0 }), [GRABBED_FROM_WORDS.feed]);
  assert.deepEqual(theirWhy(line), []);
});

test("a read line writes how far the history is read as a clock time", () => {
  const at = (day: number, hour: number, minute: number) => new Date(2026, 11, day, hour, minute).toISOString();
  const now = new Date(2026, 11, 15, 10, 34).getTime();
  const today = { read_at: at(15, 10, 30), read_to: at(15, 6, 30), late: false };
  assert.match(readLines({ sonarr: today, radarr: null }, now)[0].words, /\b06:30, 4 mins ago$/);
  const earlier = { ...today, read_to: at(12, 6, 30) };
  assert.match(readLines({ sonarr: earlier, radarr: null }, now)[0].words, /\b12 Dec 2026, 06:30, 4 mins ago$/);
});
