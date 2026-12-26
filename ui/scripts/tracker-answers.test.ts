// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { searchesOf, trackerAnswers, trackerLine } from "../src/tracker-answers.ts";
import type { SearchTerms, StepResult } from "../src/types.ts";

const search = (indexer_id: string, releases: number, failed: SearchTerms["failed"] = null): SearchTerms => ({ indexer_id, terms: "tt0000042", releases, failed });
const read = (terms: SearchTerms[], unsearched?: string[]) => trackerAnswers(terms, unsearched).map(({ tracker, releases, failed, searches }) => [tracker, releases, failed, searches.length]);

test("a Tracker's searches add up to one answer, in the order asked", () => {
  assert.deepEqual(read([search("fern", 2), search("bay", 0), search("fern", 3)]), [
    ["fern", 5, null, 2],
    ["bay", 0, null, 1],
  ]);
});

test("a Tracker failed only when none of its searches was answered", () => {
  assert.deepEqual(read([search("bay", 0, "refused")]), [["bay", 0, "refused", 1]]);
  assert.deepEqual(read([search("bay", 1), search("bay", 0, "unanswered")]), [["bay", 1, null, 2]]);
});

test("a failed Tracker an older build stored without its search still has its answer", () => {
  assert.deepEqual(read([search("fern", 0), search("bay", 0, "quota_spent")], ["bay", "elm"]), [
    ["fern", 0, null, 1],
    ["bay", 0, "quota_spent", 1],
    ["elm", 0, "failed", 0],
  ]);
});

test("Choose's line keeps each Tracker's place as they answer", () => {
  const marks = (asking: string[], terms: SearchTerms[], unsearched: string[] = []) => trackerLine(asking, terms, unsearched).map(({ tracker, answer }) => `${tracker} ${answer ? (answer.failed ?? "answered") : "asking"}`);
  assert.deepEqual(marks(["bay", "elm", "fern"], []), ["bay asking", "elm asking", "fern asking"]);
  assert.deepEqual(marks(["bay"], [search("fern", 2), search("elm", 0, "rate_limited")]), ["bay asking", "elm rate_limited", "fern answered"]);
  assert.deepEqual(marks([], [search("fern", 2), search("bay", 1)], ["elm"]), ["bay answered", "elm failed", "fern answered"]);
});

test("a Job's searches are its Trackers', never a Feed's Releases or another Job's", () => {
  const step = (name: string, outcome: string, detail: object) => ({ step: name, outcome, detail: { name: "searched", indexer_ids: ["bay"], releases: 0, feed: false, ...detail } }) as unknown as StepResult;
  const steps = [
    step("feed bay", "ok", { releases: 4, feed: true }),
    step("job job_1", "ok", { releases: 4 }),
    step("indexer bay", "ok", { terms: "tt0000042", releases: 1 }),
    step("indexer bay (name)", "failed", { failed: "unanswered" }),
    step("indexer bay", "failed", {}),
  ];
  assert.deepEqual(searchesOf(steps), [
    { indexer_id: "bay", terms: "tt0000042", releases: 1, failed: null },
    { indexer_id: "bay", terms: null, releases: 0, failed: "unanswered" },
    { indexer_id: "bay", terms: null, releases: 0, failed: "failed" },
  ]);
});
