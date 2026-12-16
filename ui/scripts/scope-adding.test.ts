// node --test scripts/
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  asked,
  asks,
  episodeToggled,
  inScope,
  scopeAdding,
  scopeIsEmpty,
  seasonClick,
  seasonInScope,
  showClick,
} from "../src/scope-adding.ts";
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
  // A canceled Want's empty Scope, and a season with only some episodes asked, widen the same way.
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

// #1203: off changes only the season clicked.
test("a season clicked off on `all` keeps the seasonless Parts", () => {
  assert.deepEqual(seasonClick(want("all", { future: false }), 1, [1, 2, null]), {
    operation: "want_rescope",
    scope: { future: false, selection: { seasons: [2], parts: [], seasonless: true } },
  });
  // A chosen Scope keeps its own.
  const chosen = want({ seasons: [1, 2], parts: [], seasonless: true }, { future: false });
  assert.deepEqual(seasonClick(chosen, 1, [1, 2, null]).scope, {
    future: false,
    selection: { seasons: [2], parts: [], seasonless: true },
  });
});

test("the newest season clicked off turns new episodes off, so none of its later ones join", () => {
  assert.deepEqual(seasonClick(want("all"), 3, [1, 2, 3]), {
    operation: "want_rescope",
    scope: { future: false, selection: { seasons: [1, 2], parts: [] } },
  });
  assert.equal(seasonClick(want({ seasons: [2, 3], parts: [] }), 3, [3, 1, 2]).scope?.future, false);
  // An older season leaves new episodes as they are.
  assert.equal(seasonClick(want("all"), 2, [1, 2, 3]).scope?.future, true);
});

test("Specials clicked off turn `specials` off and leave the rest", () => {
  assert.deepEqual(seasonClick(want("all", { specials: true }), 0, [0, 1, 2]), {
    operation: "want_rescope",
    scope: { future: true, specials: false, selection: "all" },
  });
  assert.deepEqual(seasonClick(want({ seasons: [0, 1], parts: [{ season: 0, number: 2 }] }, { specials: true }), 0, [0, 1]), {
    operation: "want_rescope",
    scope: { future: true, specials: false, selection: { seasons: [1], parts: [] } },
  });
});

test("the last season clicked off cancels the Want", () => {
  assert.deepEqual(seasonClick(want({ seasons: [2], parts: [] }, { future: false }), 2, [1, 2]), { operation: "want_cancel" });
  assert.deepEqual(seasonClick(want("all", { future: false }), 1, [1]), { operation: "want_cancel" });
  // The newest, with new episodes on: turning them off leaves nothing.
  assert.deepEqual(seasonClick(want({ seasons: [3], parts: [] }), 3, [1, 2, 3]), { operation: "want_cancel" });
  // Seasonless Parts or another season's episode keep it.
  assert.equal(seasonClick(want("all", { future: false }), 1, [1, null]).operation, "want_rescope");
  const episode = want({ seasons: [2], parts: [{ season: 1, number: 3 }] }, { future: false });
  assert.equal(seasonClick(episode, 2, [1, 2]).operation, "want_rescope");
});

test("an empty Scope is the server's canceled one", () => {
  assert.equal(scopeIsEmpty({ future: false, selection: { seasons: [], parts: [] } }), true);
  assert.equal(scopeIsEmpty({ future: true, selection: { seasons: [], parts: [] } }), false);
  assert.equal(scopeIsEmpty({ future: false, selection: { seasons: [], parts: [], seasonless: true } }), false);
  assert.equal(scopeIsEmpty({ future: false, selection: "all" }), false);
});

test("Specials read on only when the Scope takes them", () => {
  assert.equal(seasonInScope(want("all"), 0), false);
  assert.equal(seasonInScope(want("all", { specials: true }), 0), true);
  assert.equal(seasonInScope(want({ seasons: [0], parts: [] }), 0), true);
});

test("an episode asked for names only that episode", () => {
  assert.deepEqual(asked({ season: 3, number: 4 }), { future: false, selection: { seasons: [], parts: [{ season: 3, number: 4 }] } });
});

test("no Want or a canceled one asks again through the Add dialog", () => {
  assert.equal(asks({ state: "canceled" }), true);
  assert.equal(asks(null), true);
  assert.equal(asks({ state: "missing" }), false);
});

test("an open Want's clicks call want_add or want_rescope", () => {
  const scope = want({ seasons: [2, 3], parts: [] });
  assert.deepEqual(showClick(scope, show, { season: 3, number: 1 }), { operation: "want_add", scope: asked({ season: 3, number: 1 }) });
  assert.deepEqual(showClick(scope, show, { season: 2 }), {
    operation: "want_rescope",
    scope: { ...scope, selection: { seasons: [3], parts: [] } },
  });
});

test("inScope agrees with the server's Scope::includes", () => {
  assert.ok(includesCases.length > 0);
  for (const { scope, part, in: included } of includesCases) {
    assert.equal(inScope(scope, part), included, JSON.stringify({ scope, part }));
  }
});

test("ticking an episode in the picker keeps the seasonless Parts", () => {
  const scope: Scope = { selection: { seasons: [1], parts: [], seasonless: true }, future: false };
  const on = episodeToggled(scope, { season: 2, number: 3 }, true, []);
  assert.deepEqual(on.selection, { seasons: [1], parts: [{ season: 2, number: 3 }], seasonless: true });
  const off = episodeToggled(on, { season: 2, number: 3 }, false, []);
  assert.deepEqual(off.selection, { seasons: [1], parts: [], seasonless: true });
});
