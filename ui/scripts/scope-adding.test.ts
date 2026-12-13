// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { scopeAdding } from "../src/scope-adding.ts";
import type { Part, PartGroup, PartState, Scope } from "../src/types.ts";

const season = (n: number, states: PartState[]): PartGroup => ({
  season: n,
  parts: states.map(
    (state, i) =>
      ({ season: n, number: i + 1, state, id: `part_${n}_${i + 1}`, title_id: "title_x", name: null }) as unknown as Part,
  ),
});

// Seasons 1 and 2 in the Library, season 3 not wanted; no Want yet.
const show = [season(1, ["available", "available"]), season(2, ["available", "available"]), season(3, ["skipped", "skipped"])];
const noWant: Scope = { selection: "all", future: true };
const heldParts = [
  { season: 1, number: 1 },
  { season: 1, number: 2 },
  { season: 2, number: 1 },
  { season: 2, number: 2 },
];

test("an episode beside held seasons asks for that episode only", () => {
  assert.deepEqual(scopeAdding(show, { season: 3, number: 1 }, noWant).selection, {
    seasons: [],
    parts: [...heldParts, { season: 3, number: 1 }],
  });
});

test("a season beside held seasons asks for that season whole", () => {
  assert.deepEqual(scopeAdding(show, { season: 3 }, noWant).selection, { seasons: [3], parts: heldParts });
});

test("a season part held, part wanted stays whole", () => {
  const partly = [season(1, ["available", "missing"]), season(2, ["skipped", "skipped"])];
  assert.deepEqual(scopeAdding(partly, { season: 2, number: 1 }, noWant).selection, {
    seasons: [1],
    parts: [{ season: 2, number: 1 }],
  });
});
