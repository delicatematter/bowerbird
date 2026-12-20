// pnpm check
// BEHAVIORS.md 8.14: a film or show matched to the wrong one is matched again from its page.
import assert from "node:assert/strict";
import { test } from "node:test";
import { heldRunningSeconds, lengthAgainst, offersRematch, rematchInput } from "../src/rematch.ts";
import type { Title, TitleFile, TitleMetadata } from "../src/types.ts";

const title = (more: Partial<Title> = {}) =>
  ({ id: "title_1", kind: "film", name: "A Made-Up Film", needs_pick: false, ids: { tmdb_id: 11 }, ...more }) as unknown as Title;

test("a matched film or show offers Change match, with or without a Want", () => {
  assert.equal(offersRematch(title(), null), true);
  assert.equal(offersRematch(title(), { matched: true }), true);
});

test("one still matching, needing a match, or with no id has no match to change", () => {
  assert.equal(offersRematch(title(), { matched: false }), false);
  assert.equal(offersRematch(title({ needs_pick: true }), null), false);
  assert.equal(offersRematch(title({ ids: {} } as Partial<Title>), null), false);
});

test("the pick refreshes the same Title onto the picked ids", () => {
  const picked = { ids: { tmdb_id: 22, imdb_id: "tt0000022" } } as unknown as TitleMetadata;
  assert.deepEqual(rematchInput(title(), picked), { title_id: "title_1", tmdb_id: 22, imdb_id: "tt0000022" });
});

// Mutation: the first piece alone, not added up: 3000, not 5800.
test("the held film's running time adds its pieces, and is none while one is unread", () => {
  const file = (more: Partial<TitleFile>) => ({ piece: null, running_seconds: 600, ...more }) as TitleFile;
  assert.equal(heldRunningSeconds([file({ running_seconds: 5820 })]), 5820);
  assert.equal(heldRunningSeconds([file({ piece: 1, running_seconds: 3000 }), file({ piece: 2, running_seconds: 2800 })]), 5800);
  assert.equal(heldRunningSeconds([file({ piece: 1 }), file({ piece: 2, running_seconds: null })]), undefined);
  assert.equal(heldRunningSeconds([file({ not_found: true })]), undefined);
  assert.equal(heldRunningSeconds([file({ piece: 1, running_seconds: 3000 }), file({ piece: 2, not_found: true })]), undefined);
  assert.equal(heldRunningSeconds([]), undefined);
});

// Mutation: `<=` to `<` in `lengthAgainst`: 110 against 100 reads Longer.
test("an entry is marked only when more than a tenth off the held film", () => {
  assert.equal(lengthAgainst(97 * 60, 24), "shorter");
  assert.equal(lengthAgainst(97 * 60, 95), undefined);
  assert.equal(lengthAgainst(100 * 60, 110), undefined);
  assert.equal(lengthAgainst(100 * 60, 111), "longer");
});
