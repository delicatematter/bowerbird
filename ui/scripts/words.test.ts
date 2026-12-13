// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Feed, ListedIndexer } from "../src/types.ts";
import { configItemWords, indexerState, newestFirst } from "../src/words.ts";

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
