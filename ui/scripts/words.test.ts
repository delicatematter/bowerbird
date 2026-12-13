// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Feed, ListedIndexer } from "../src/types.ts";
import { configItemWords, inClientWords, indexerState, newestFirst, partWord, seasonWords } from "../src/words.ts";

test("seasons newest first, an unnumbered group after them, Specials last", () => {
  const seasons = [0, 1, null, 3, 2].map((season) => ({ season }));
  assert.deepEqual(
    newestFirst(seasons).map((group) => group.season),
    [3, 2, 1, null, 0],
  );
});

test("the one Library is named once; other Config items by kind and id", () => {
  assert.equal(configItemWords("library", "library"), "Library");
  assert.equal(configItemWords("profile", "hd"), "Profile hd");
});

test("an Indexer's state: off unlisted, then sign-in held, paused, failing, down, signed in, ready", () => {
  const listed = (more: Partial<ListedIndexer> = {}) =>
    ({ id: "td", rate_limit: { per_minute: 10, burst: 5 }, signed_in: false, ...more }) as ListedIndexer;
  const feed = (more: Partial<Feed>) => ({ polled_at: "2026-12-13T04:00:00Z", error: null, failing: null, ...more }) as Feed;
  const paused = { refused_until: "2026-12-13T05:00:00Z" };
  assert.equal(indexerState(undefined, undefined), "off");
  const hold = { since: "2026-12-13T03:00:00Z", why: "unanswered", message: "x" } as const;
  assert.equal(indexerState(listed({ sign_in_hold: hold, ...paused }), feed({ failing: "x" })), "sign_in_held");
  assert.equal(indexerState(listed(paused), feed({ failing: "x" })), "paused");
  assert.equal(indexerState(listed(), feed({ failing: "x", error: "y" })), "failing");
  assert.equal(indexerState(listed({ signed_in: true }), feed({ error: "y" })), "down");
  assert.equal(indexerState(listed({ signed_in: true }), feed({})), "signed_in");
  assert.equal(indexerState(listed(), undefined), "ready");
});

test("an episode row says its state once: the second column holds the client's percent, or nothing", () => {
  assert.equal(partWord("downloading", { state: "queued" }), "Queued");
  assert.equal(inClientWords({ progress: 0 }), null);
  assert.equal(partWord("downloading", { state: "downloading" }), "Downloading");
  assert.equal(inClientWords({ progress: 0.426 }), "42%");
  assert.equal(partWord("available"), "In library");
});

test("a season with episodes not out yet counts held and out apart from its size", () => {
  const counts = { parts_missing: 0, parts_needs_help: 0, parts_processing: 0, parts_unreleased: 0 };
  const parts = (aired: number, total: number) => Array.from({ length: total }, (_, i) => ({ out: i < aired }));
  assert.equal(
    seasonWords({ ...counts, parts_available: 7, parts_out_all: 8, parts: parts(8, 20) }),
    "7 in library · 8 of 20 out",
  );
  assert.equal(
    seasonWords({ ...counts, parts_unreleased: 3, parts_missing: 1, parts_available: 7, parts_out_all: 8, parts: parts(8, 20) }),
    "7 in library · 8 of 20 out · 1 missing",
  );
  assert.equal(
    seasonWords({ ...counts, parts_available: 7, parts_out_all: 20, parts: parts(20, 20) }),
    "7 of 20 episodes in library",
  );
});

test("a Specials season with skipped specials that have all aired counts only those not skipped", () => {
  const counts = { parts_missing: 0, parts_needs_help: 0, parts_processing: 0, parts_unreleased: 0 };
  const parts = Array.from({ length: 30 }, () => ({ out: true }));
  assert.equal(seasonWords({ ...counts, parts_available: 2, parts_out_all: 2, parts }), "2 of 2 episodes in library");
});
