// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  NOT_CONNECTED,
  addressOf,
  appOf,
  emptyOf,
  filterOf,
  namedBefore,
  namedWords,
  openedJob,
  readLines,
  sidesOf,
  theirHead,
  theirLines,
  theirQuality,
  theirWhy,
  unexpected,
  whyOf as whyIn,
} from "../src/compare.ts";
import { inShadow } from "../src/nav.ts";
import type { BowerbirdLine, BowerbirdNothing, CompareRow, Facts, Point, TheirLine } from "../src/types.ts";
import { COMPARE_WHY, GRABBED_FROM_WORDS, NOTHING, NOTHING_YET, NOT_SCORED, SEARCH_FAILURE_WORDS, chosenWords, gapWords, packApart, ruledOutWords } from "../src/words.ts";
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
  ids: { kind: "film", tmdb_id: 900001 },
  name: "Paper Lanterns",
  outcome,
  parts: null,
  theirs: { lines: [], facts: null, not_scored: null, nothing: null },
  bowerbird: { lines: [], facts: null, not_scored: null, nothing: null },
  title_id: "title_01",
  your_file: null,
  year: 2025,
  ...more,
});

/** One made-up row of each kind, as compare_list answers them. */
const ROWS = {
  matched: row("matched", {
    bowerbird: { lines: [ours("2026-12-14T10:02:00Z")], facts: null, not_scored: null, nothing: null },
    theirs: { lines: [theirs("2026-12-14T10:40:00Z"), theirs("2026-12-14T11:05:00Z", "imported")], facts: null, not_scored: null, nothing: null },
  }),
  release: row("differed", {
    name: "Quiet Harbor",
    parts: "S02E01–E10",
    bowerbird: {
      lines: [ours("2026-12-13T22:14:00Z", "Quiet.Harbor.S02.1080p-GRP"), ours("2026-12-14T06:30:00Z", "Quiet.Harbor.S02.2160p-GRP")],
      nothing: null,
    },
    theirs: { lines: [theirs("2026-12-13T21:50:00Z", "grabbed", "sonarr")], facts: null, not_scored: null, nothing: null },
  }),
  bowerbirdNothing: row("differed", {
    theirs: { lines: [theirs("2026-12-12T03:10:00Z")], facts: null, not_scored: null, nothing: null },
    bowerbird: {
      lines: [],
      facts: null,
      not_scored: null,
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
    bowerbird: { lines: [ours("2026-12-11T19:00:00Z")], facts: null, not_scored: null, nothing: null },
    theirs: { lines: [], facts: null, not_scored: null, nothing: "met" },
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
  assert.equal(readLines({ sonarr: null, radarr: late }, Date.now())[0].late, true);
});

test("a read the server served on time turns Late on the page's clock after two polls", () => {
  const now = Date.parse("2026-12-15T08:00:00Z");
  const read = { read_at: "2026-12-15T07:29:00Z", read_to: "2026-12-15T07:00:00Z", late: false };
  assert.equal(readLines({ sonarr: read, radarr: null }, now)[0].late, true);
  assert.deepEqual(numbersIn(readLines({ sonarr: read, radarr: null }, now)[0].words), ["31"], "and how long ago it was read");
  const fresh = { ...read, read_at: "2026-12-15T07:31:00Z" };
  assert.equal(readLines({ sonarr: fresh, radarr: null }, now)[0].late, false);
});

test("with no source stored their column says so", () => {
  assert.equal(theirHead({ sonarr: false, radarr: false }), NOT_CONNECTED);
  assert.equal(theirHead({ sonarr: true, radarr: true }), "Sonarr · Radarr");
  assert.equal(theirHead({ sonarr: false, radarr: true }), "Radarr");
  assert.equal(appOf(ROWS.release), "Sonarr");
  assert.equal(appOf(ROWS.theirNothing), "Radarr", "a film they took nothing for");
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
  const same = { lines: [], facts: null, not_scored: null, nothing: { cause: "same_as_their_file", job_id: "job_23" } } as const;
  assert.equal(openedJob(row("matched", { bowerbird: same, theirs: ROWS.bowerbirdNothing.theirs })), "job_23");
  const searching = { lines: [], facts: null, not_scored: null, nothing: { cause: "choosing", job_id: null } } as const;
  assert.equal(openedJob(row("differed", { bowerbird: searching })), undefined, "Compare's own search is no job");
  const unseen = { lines: [], facts: null, not_scored: null, nothing: { cause: "not_seen", failed: [], verdict: null } } satisfies CompareRow["bowerbird"];
  assert.equal(openedJob(row("differed", { bowerbird: unseen, theirs: ROWS.bowerbirdNothing.theirs })), undefined);
  const feed: BowerbirdNothing = {
    cause: "ruled_out",
    by: { kind: "feed", indexer_id: "tracker", seen_at: "2026-12-12T02:00:00Z" },
    judged_at: "2026-12-14T09:00:00Z",
    reason: null,
    beaten_by: null,
  };
  const ruled = { lines: [], facts: null, not_scored: null, nothing: feed };
  assert.equal(openedJob(row("differed", { bowerbird: ruled, theirs: ROWS.bowerbirdNothing.theirs })), undefined);
  const searched: BowerbirdLine = { ...ours("2026-12-14T10:40:00Z"), job_id: null };
  const alone = { lines: [searched], facts: null, not_scored: null, nothing: null };
  assert.equal(openedJob(row("differed", { bowerbird: alone, theirs: ROWS.bowerbirdNothing.theirs })), undefined);
  const both = { lines: [ours("2026-12-14T06:00:00Z"), searched], facts: null, not_scored: null, nothing: null };
  assert.equal(openedJob(row("differed", { bowerbird: both })), "job_06");
  const beside = { lines: [ours("2026-12-14T06:00:00Z")], facts: null, not_scored: null, nothing: ROWS.bowerbirdNothing.bowerbird.nothing };
  assert.equal(openedJob(row("differed", { bowerbird: beside })), "job_06", "its choice's, though an earlier job ruled theirs out");
});

test("their why is what found the grab, and a score when not 0", () => {
  const line = theirs("2026-12-10T08:00:00Z");
  assert.deepEqual(theirWhy({ ...line, grabbed_from: "pick", score: 35 }), [GRABBED_FROM_WORDS.pick, theirWhy({ ...line, score: 35 })[0]]);
  assert.match(theirWhy({ ...line, score: 35 })[0], /Radarr.* 35$/);
  assert.deepEqual(theirWhy({ ...line, grabbed_from: "feed", score: 0 }), [GRABBED_FROM_WORDS.feed]);
  assert.deepEqual(theirWhy(line), []);
});

const whyOf = (row: CompareRow) => whyIn(row, (id) => `Tracker ${id}`);

/** A side's facts with these points. */
const scored = (points: Partial<Record<Point, number>>, more: Partial<Facts> = {}): Facts => {
  const parts = Object.entries(points).map(([point, points]) => ({ point: point as Point, points }));
  return {
    beside_another: false,
    bytes_per_hour: 7_000_000_000,
    hdr: "sdr",
    language: "original",
    level: 1,
    resolution: "2160p",
    source: "web_dl",
    target: null,
    tracker: null,
    score: { total: parts.reduce((sum, part) => sum + part.points, 0), parts },
    ...more,
  };
};
const grab = theirs("2026-12-14T10:00:00Z");
const choice = ours("2026-12-14T10:05:00Z", "Paper.Lanterns.2025.2160p.WEB-DL-OTHER");
/** A Differed row with what each side took and the file held, each by its score. */
const against = (sides: { theirs?: Facts; ours?: Facts; file?: Facts; nothing?: BowerbirdNothing; outcome?: CompareRow["outcome"] }): CompareRow =>
  row(sides.outcome ?? "differed", {
    theirs: { lines: sides.theirs ? [grab] : [], facts: sides.theirs ?? null, not_scored: null, nothing: sides.theirs ? null : "met" },
    bowerbird: { lines: sides.ours ? [choice] : [], facts: sides.ours ?? null, not_scored: null, nothing: sides.nothing ?? null },
    your_file: sides.file ?? null,
  });
const low = scored({ level: 5000 });
const high = scored({ level: 5000, on_target: 600 }, { target: { rate: "9GB/h", tolerance: "20%" } });
const unseen: BowerbirdNothing = { cause: "not_seen", failed: [], verdict: null };
const ruledOut: BowerbirdNothing = { cause: "ruled_out", by: { kind: "search" }, judged_at: grab.at, reason: "year 2018, not 2019", beaten_by: null };

test("a side that took nothing shows its file's score, and Diff is Bowerbird's less theirs", () => {
  const kept = sidesOf(against({ theirs: high, file: low, nothing: unseen }));
  assert.deepEqual([kept.theirs.score, kept.theirs.kept, kept.bowerbird.score, kept.bowerbird.kept, kept.diff], [5600, false, 5000, true, -600]);
  assert.equal(sidesOf(against({ ours: high, file: low })).diff, 600);
  const none = sidesOf(against({ theirs: high, nothing: unseen }));
  assert.deepEqual([none.bowerbird.words, none.diff], [NOTHING, undefined]);
  const choosing = sidesOf(against({ theirs: high, nothing: { cause: "choosing", job_id: "job_1" } }));
  assert.equal(choosing.bowerbird.words, NOTHING_YET);
  // A file held is said so, whether anything scores it or not.
  const lowest = scored({}, { level: null, score: null });
  for (const { theirs, bowerbird } of [sidesOf(against({ theirs: high, file: lowest, nothing: unseen })), sidesOf(against({ ours: high, file: lowest }))]) {
    const kept = theirs.score == null ? theirs : bowerbird;
    assert.deepEqual([kept.words, kept.kept], [NOT_SCORED, true]);
  }
  assert.equal(sidesOf(against({ theirs: high, file: { ...lowest, incomplete: true }, nothing: unseen })).bowerbird.words, NOTHING, "a file cut short is none");
  // A release that meets no level has no score, whatever file is held.
  const below = sidesOf({ ...against({ theirs: high, ours: low, file: low }), theirs: { lines: [grab], facts: null, not_scored: null, nothing: null } });
  assert.deepEqual([below.theirs.words, below.theirs.kept, below.diff], [NOT_SCORED, false, undefined]);
});

test("a job's score reads as its row's, the points for a whole season apart", () => {
  const { score, pack } = packApart(scored({ level: 5000, full_season: 1000, on_target: 600 }).score!);
  assert.deepEqual([score.total, score.parts.map((part) => part.point), pack.map((part) => part.points)], [5600, ["level", "on_target"], [1000]]);
});

test("only a row where Bowerbird did worse is unexpected", () => {
  const cases: [string, CompareRow, boolean][] = [
    ["it scores higher", against({ theirs: low, ours: high }), false],
    ["it scores lower", against({ theirs: high, ours: low }), true],
    ["lower, but within the threshold", against({ theirs: high, ours: low, outcome: "matched" }), false],
    ["it took nothing and holds no file", against({ theirs: low, nothing: unseen }), true],
    ["it kept a file that scores lower", against({ theirs: high, file: low, nothing: unseen }), true],
    ["it kept a file below every level", against({ theirs: low, file: scored({}, { level: null, score: null }), nothing: unseen }), true],
    ["it kept a file that scores higher", against({ theirs: low, file: high, nothing: { cause: "same_as_their_file", job_id: "job_1" } }), false],
    ["it kept that file and ruled theirs out", against({ theirs: low, file: high, nothing: ruledOut }), true],
    ["it ruled theirs out and chose a better one", against({ theirs: low, ours: high, nothing: ruledOut }), false],
    ["it is still choosing", against({ theirs: low, nothing: { cause: "choosing", job_id: "job_1" } }), false],
    ["it still looks it up", against({ theirs: low, nothing: { cause: "not_matched" } }), false],
    ["the source had not listed it", against({ theirs: high, file: low, nothing: { cause: "not_listed" } }), false],
    ["it is not in Bowerbird", against({ theirs: low, nothing: { cause: "not_wanted" } }), true],
    ["only Bowerbird chose, better than the file", against({ ours: high, file: low }), false],
    ["only Bowerbird chose, with no file", against({ ours: high }), false],
  ];
  for (const [about, row, red] of cases) assert.equal(unexpected(row), red, about);
});

test("two scores apart are told by the point that set them furthest apart, on the winner's side", () => {
  const why = (ours: Facts, theirs: Facts) => whyOf(against({ ours, theirs }));
  const closer = why(high, low);
  assert.equal(closer, gapWords("on_target", true, true, high.target));
  assert.deepEqual(numbersIn(closer), ["9"], "the target it is closer to");
  assert.equal(why(low, high), gapWords("on_target", false, false, high.target), "the other way round, their target");
  const dub = scored({ level: 5000, on_target: 100, language: 300, hdr: 100 });
  assert.equal(why(dub, high), gapWords("on_target", false, true, high.target), "not the language, which it has more of");
  assert.equal(why(dub, low), gapWords("language", true, true));
  const tv = scored({ level: 5000, recorded_from_tv: -300 });
  assert.equal(why(low, tv), gapWords("recorded_from_tv", true, false), "a point only theirs has, which costs it");
});

test("a row says why the outcome is what it is", () => {
  const two = { acceptable: 4, decided_by: "score" } as const;
  assert.equal(whyOf(against({ ours: high, theirs: low, outcome: "matched" })), "", "a match needs no reason");
  assert.match(whyOf(against({ ours: high, theirs: low, nothing: ruledOut })), /2018.*2019/, "ruled out, though Bowerbird scores higher");
  assert.equal(whyOf(against({ ours: low, theirs: high, nothing: unseen })), COMPARE_WHY.neverSaw("Radarr"));
  const down: BowerbirdNothing = { ...unseen, failed: [{ indexer_id: "moth", failed: "refused" }] };
  for (const sides of [{ ours: low, theirs: high }, { theirs: high }])
    assert.match(whyOf(against({ ...sides, nothing: down })), new RegExp(`^${COMPARE_WHY.neverSaw("Radarr")}.*Tracker moth: ${SEARCH_FAILURE_WORDS.refused}$`), "the tracker that failed");
  const unscored = (ours: string | null, more: Partial<CompareRow> = {}) => {
    const whole = against({ ours: low, theirs: high });
    return whyOf({ ...whole, ...more, bowerbird: { ...whole.bowerbird, facts: null, not_scored: ours } });
  };
  assert.equal(unscored("turned down: meets no level of hd: 1080p of unknown size, and 1080p has a size range"), COMPARE_WHY.sizeUnknown, "a choice kept by its name");
  assert.equal(unscored(null), COMPARE_WHY.noProfile);
  const both: BowerbirdNothing = { ...unseen, failed: [...down.failed, { indexer_id: "fern", failed: "unanswered" }] };
  assert.match(whyOf(against({ theirs: high, nothing: both })), /\b2\b/, "of several, how many");
  assert.equal(whyOf(against({ ours: high, theirs: low, nothing: unseen })), gapWords("on_target", true, true, high.target), "not the reason where Bowerbird did better");
  assert.equal(whyOf(against({ theirs: low, file: high, nothing: { cause: "same_as_their_file", job_id: "job_1" } })), COMPARE_WHY.notBetter);
  const upgrade: BowerbirdNothing = { cause: "not_seen", failed: [], verdict: { verdict: "turned_down", by: "upgrade", level: null, reason: "score_short" } };
  assert.equal(whyOf(against({ theirs: low, file: high, nothing: upgrade })), COMPARE_WHY.notBetter, "unseen, and no better than the file");
  assert.equal(whyOf(against({ theirs: low, nothing: { cause: "not_wanted" } })), COMPARE_WHY.notWanted);
  assert.equal(whyOf({ ...against({ theirs: low, nothing: { cause: "not_wanted" } }), title_id: null }), COMPARE_WHY.notInBowerbird);
  const alone = against({ ours: high });
  alone.bowerbird.lines = [{ ...choice, why: two }];
  assert.match(whyOf(alone).toLowerCase(), new RegExp(`${chosenWords(two)}$`), "with no file, why it won");
  assert.match(whyOf({ ...alone, your_file: low }), new RegExp(`${gapWords("on_target", true, true, high.target)}$`), "with one, what betters it");
});

test("a reason keeps its facts and loses its codes", () => {
  const facts: [string, string[]][] = [
    ["meets no level of 2160p: Blu-ray 2160p remux, HEVC, 82GB, 41GB/h, max 23GB/h", ["41", "23"]],
    ["meets no level: WEB-DL 1080p, 2GB, 2GB/h, min 3GB/h, running time assumed", ["2", "3"]],
    ["meets no level: WEB-DL 720p, H.264, 4GB, no level for 720p", ["720"]],
    ["turned down: year 2018, not 2019", ["2018", "2019"]],
    ["year 2018, not 2019", ["2018", "2019"]],
    ["turned down: tmdb id 900002, not 900001", []],
    ["does not hold S03E01", ["03", "01"]],
    ["also holds S01E02, left out by hand", ["01", "02"]],
    ["also holds S01E02, which is unreleased", ["01", "02"]],
    ["a full season, and only S01E05 is missing: its own release is waited for", ["01", "05"]],
    ["refused before: stalled: no data for 20 minutes", ["20"]],
  ];
  for (const [line, numbers] of facts) {
    const words = ruledOutWords(line);
    assert.deepEqual(numbersIn(words), numbers, words);
    assert.doesNotMatch(words, /turned down|meets no level|refused before/);
  }
  const both = ruledOutWords('turned down: names "Quill; Ink", not "Quill"; 0 seeders').split(" · ");
  assert.equal(both.length, 2, "each rule once, a quoted name whole");
  assert.match(both[0], /Quill; Ink/);
  assert.match(ruledOutWords("turned down: a rule of its own"), /a rule of its own$/i, "an unknown reason stays");
});

test("a grab carries the time of its import, and an import of another name stands alone", () => {
  const imported = theirs("2026-12-14T11:00:00Z", "imported");
  const other = { ...theirs("2026-12-14T12:00:00Z", "imported"), release: "Paper.Lanterns.2025.1080p" };
  assert.deepEqual(
    theirLines([grab, imported, other]).map(({ line, imported }) => [line.at, imported]),
    [
      [grab.at, imported.at],
      [other.at, undefined],
    ],
  );
});
