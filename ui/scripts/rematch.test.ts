// node --test scripts/
// BEHAVIOURS.md 8.14: a film or show matched to the wrong one is matched again from its page.
import assert from "node:assert/strict";
import { test } from "node:test";
import { offersRematch, rematchInput } from "../src/rematch.ts";
import type { Title, TitleMetadata } from "../src/types.ts";

const title = (more: Partial<Title> = {}) =>
  ({ id: "title_1", kind: "film", name: "A Made-Up Film", needs_pick: false, ids: { tmdb_id: 11 }, ...more }) as unknown as Title;

test("a matched film or show offers Change match, with or without a Want", () => {
  assert.equal(offersRematch(title(), null), true);
  assert.equal(offersRematch(title(), { matched: true }), true);
});

test("one still matching, waiting for a pick, or with no id has no match to change", () => {
  assert.equal(offersRematch(title(), { matched: false }), false);
  assert.equal(offersRematch(title({ needs_pick: true }), null), false);
  assert.equal(offersRematch(title({ ids: {} } as Partial<Title>), null), false);
});

test("the pick refreshes the same Title onto the picked ids", () => {
  const picked = { ids: { tmdb_id: 22, imdb_id: "tt0000022" } } as unknown as TitleMetadata;
  assert.deepEqual(rematchInput(title(), picked), { title_id: "title_1", tmdb_id: 22, imdb_id: "tt0000022" });
});
