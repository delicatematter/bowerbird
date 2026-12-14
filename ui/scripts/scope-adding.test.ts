// node --test scripts/
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { asked, asks, inScope, scopeAdding, seasonClick, seasonInScope, showClick } from "../src/scope-adding.ts";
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

const want = (selection: Scope["selection"], more: Partial<Scope> = {}): Scope => ({ selection, future: true, ...more });

test("a season clicked on calls want_add with that season alone, leaving the Want's future", () => {
  assert.deepEqual(seasonClick(want({ seasons: [1], parts: [] }), 2, [1, 2, 3]), {
    operation: "want_add",
    scope: { future: false, selection: { seasons: [2], parts: [] } },
  });
  // A cancelled Want's empty Scope, and a season with only some episodes asked, widen the same way.
  assert.equal(seasonClick(want({ seasons: [], parts: [] }, { future: false }), 2, [2]).operation, "want_add");
  assert.equal(seasonClick(want({ seasons: [], parts: [{ season: 2, number: 1 }] }), 2, [2]).operation, "want_add");
});

test("a season clicked off calls want_rescope with every other season it had", () => {
  const chosen = want({ seasons: [1, 2], parts: [{ season: 2, number: 3 }, { season: 3, number: 1 }] });
  assert.deepEqual(seasonClick(chosen, 2, [1, 2, 3]), {
    operation: "want_rescope",
    scope: { future: true, selection: { seasons: [1], parts: [{ season: 3, number: 1 }] } },
  });
  // `all` leaves Specials out unless it takes them.
  assert.deepEqual(seasonClick(want("all"), 2, [0, 1, 2, 3]).scope.selection, { seasons: [1, 3], parts: [] });
  assert.deepEqual(seasonClick(want("all", { specials: true }), 2, [0, 1, 2]).scope.selection, { seasons: [0, 1], parts: [] });
});

test("Specials read on only when the Scope takes them", () => {
  assert.equal(seasonInScope(want("all"), 0), false);
  assert.equal(seasonInScope(want("all", { specials: true }), 0), true);
  assert.equal(seasonInScope(want({ seasons: [0], parts: [] }), 0), true);
});

test("an episode asked for names only that episode", () => {
  assert.deepEqual(asked({ season: 3, number: 4 }), { future: false, selection: { seasons: [], parts: [{ season: 3, number: 4 }] } });
});

test("no Want or a cancelled one asks again through the Add dialog", () => {
  assert.equal(asks({ state: "cancelled" }), true);
  assert.equal(asks(null), true);
  assert.equal(asks({ state: "missing" }), false);
});

test("an open Want's clicks call want_add or want_rescope", () => {
  const scope = want({ seasons: [3], parts: [] });
  assert.deepEqual(showClick(scope, show, { season: 3, number: 1 }), { operation: "want_add", scope: asked({ season: 3, number: 1 }) });
  assert.deepEqual(showClick(scope, show, { season: 3 }), {
    operation: "want_rescope",
    scope: { ...scope, selection: { seasons: [], parts: [] } },
  });
});

test("inScope agrees with the server's Scope::includes", () => {
  assert.ok(includesCases.length > 0);
  for (const { scope, part, in: included } of includesCases) {
    assert.equal(inScope(scope, part), included, JSON.stringify({ scope, part }));
  }
});
