// node --test scripts/
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { inScope, scopeAdding } from "../src/scope-adding.ts";
import type { Part, PartNumber, PartState, Scope } from "../src/types.ts";

const season = (n: number, states: PartState[]) => ({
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

test("a season served without its Parts is all skipped: only the target joins", () => {
  const folded = [season(1, ["available", "available"]), { season: 2 }, { season: 3, parts: null }];
  assert.deepEqual(scopeAdding(folded, { season: 2 }, noWant).selection, {
    seasons: [2],
    parts: [
      { season: 1, number: 1 },
      { season: 1, number: 2 },
    ],
  });
  assert.deepEqual(scopeAdding(folded, { season: 3, number: 4 }, noWant).selection, {
    seasons: [],
    parts: [
      { season: 1, number: 1 },
      { season: 1, number: 2 },
      { season: 3, number: 4 },
    ],
  });
});

// The cases the server's `Scope::includes` is tested on.
const includesCases: { scope: Scope; part: PartNumber; in: boolean }[] = JSON.parse(
  readFileSync(new URL("../../crates/bowerbird-core/src/scope-includes.cases.json", import.meta.url), "utf8"),
);

test("inScope agrees with the server's Scope::includes", () => {
  assert.ok(includesCases.length > 0);
  for (const { scope, part, in: included } of includesCases) {
    assert.equal(inScope(scope, part), included, JSON.stringify({ scope, part }));
  }
});
