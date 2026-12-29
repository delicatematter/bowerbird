// Which mark for cleanup a Title's page shows where: `node scripts/run.ts scripts/cleanup-state.test.ts`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { hasMark, hasOwnKeep, isSeasonKept, isTitleKept, seasonMark, titleMark } from "../src/cleanup-state.ts";
import type { CleanupState } from "../src/types.ts";

const row = (season: number | null, more: Partial<CleanupState> = {}): CleanupState => ({ season, marked_at: "2026-12-20T00:00:00Z", approved_at: null, approves_at: null, keep: false, ...more });
const kept = (season: number | null) => row(season, { marked_at: null, keep: true });
const got = (...cleanup: CleanupState[]) => ({ cleanup });

test("a season is under its own mark, else its show's, and a kept season under none", () => {
  const own = row(3, { approved_at: "2026-12-21T00:00:00Z" });
  const show = row(null);
  const all = got(show, own, kept(2));
  assert.equal(seasonMark(all, 3), own);
  assert.equal(seasonMark(all, 1), show);
  assert.equal(seasonMark(all, 2), undefined);
  assert.equal(titleMark(all), show);
  assert.equal(seasonMark(got(own), 1), undefined);
  assert.equal(titleMark(got(own)), undefined);
  assert.ok(hasMark(got(own)));
});

test("a season has its own Keep unless the show's row says the same of it", () => {
  const [sooner, later] = ["2026-12-25T00:00:00Z", "2027-01-03T00:00:00Z"];
  const show = row(null, { approves_at: later });
  const all = got(show, row(1, { approves_at: sooner }), row(2, { approves_at: later }), row(3, { approved_at: sooner }), kept(4));
  assert.deepEqual([1, 2, 3, 4, 5].map((season) => hasOwnKeep(all, season)), [true, false, true, false, false]);
  const approved = got(row(null, { approved_at: later }), row(1, { approved_at: sooner }));
  assert.equal(hasOwnKeep(approved, 1), false);
  assert.ok(hasOwnKeep(got(row(1)), 1));
  assert.equal(hasOwnKeep(got(row(1)), 2), false);
});

test("a kept show says so once, not on its seasons, and has no mark", () => {
  const show = got(kept(null), kept(2));
  assert.ok(isTitleKept(show));
  assert.equal(isSeasonKept(show, 2), false);
  assert.equal(titleMark(show), undefined);
  assert.equal(hasMark(show), false);
  assert.ok(isSeasonKept(got(kept(2)), 2));
  assert.equal(isSeasonKept(got(kept(2)), 1), false);
  assert.equal(hasMark({}), false);
});
