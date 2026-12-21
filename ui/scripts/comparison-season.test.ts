import assert from "node:assert/strict";
import { test } from "node:test";
import { bySeason, episodesIn, seasonsOf, shownFacts } from "../src/comparison-season.ts";
import type { Comparison, Facts } from "../src/types.ts";

const facts = (over: Partial<Facts> = {}): Facts => ({
  level: 1,
  resolution: "2160p",
  source: "web_dl",
  hdr: "sdr",
  bytes_per_hour: 6_000_000_000,
  language: "english",
  beside_another: false,
  tracker: "tracker-a",
  target: null,
  score: { total: 900, parts: [{ point: "on_target", points: 900 }] },
  ...over,
});

const compared = (over: Partial<Comparison>): Comparison => ({
  reason: "score_short",
  better: false,
  decided: "score",
  held: facts(),
  release: facts({ tracker: "tracker-b", score: { total: 950, parts: [] } }),
  parts: null,
  ...over,
});

test("a Parts label counts its episodes and names its season", () => {
  assert.equal(episodesIn("S03E07–E09, S03E11"), 4);
  assert.equal(episodesIn(null), 1);
  assert.equal(seasonsOf("S03E07–E09, S03E11"), "S03");
  assert.equal(seasonsOf("S01E01–E10, S02E01"), "S01–S02");
  assert.equal(seasonsOf(null), null);
});

// Mutation: weighting each line the same, not each episode: the size reads 7GB/h and the reason score_up.
test("a season's lines read as one, averaged over its episodes", () => {
  const merged = bySeason([
    compared({ parts: "S01E01–E03", held: facts({ bytes_per_hour: 6_000_000_000, score: { total: 900, parts: [] } }) }),
    compared({
      reason: "score_up",
      better: true,
      parts: "S01E04",
      held: facts({ bytes_per_hour: 8_000_000_000, score: { total: 500, parts: [] } }),
    }),
    compared({ parts: "S02E01" }),
  ]);
  assert.equal(merged.length, 2);
  const [first, second] = merged;
  assert.equal(first.parts, "S01");
  assert.equal(first.reason, "score_short");
  assert.equal(first.better, false);
  assert.equal(first.held.bytes_per_hour, 6_500_000_000);
  assert.equal(first.held.score?.total, 800);
  assert.equal(second.parts, "S02E01", "a season of one line keeps it");
});

test("a film's comparison and a shared file's stay as they are", () => {
  const film = compared({});
  const shared = compared({ reason: "file_shared", decided: null, parts: "S01E02" });
  assert.deepEqual(bySeason([film, shared]), [film, shared]);
});

// Mutation: the Tracker row kept, or equal rows kept: the list grows.
test("a table shows the deciding fact and what differs, never the Tracker", () => {
  assert.deepEqual(shownFacts(compared({})), ["score"]);
  assert.deepEqual(
    shownFacts(compared({ decided: "level", reason: "level_up", release: facts({ level: 2, resolution: "1080p", tracker: "tracker-b" }) })),
    ["level"],
  );
  assert.deepEqual(shownFacts(compared({ release: facts({ hdr: "hdr10", score: { total: 950, parts: [] } }) })), ["hdr", "score"]);
});
