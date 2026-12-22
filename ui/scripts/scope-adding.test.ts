// pnpm check
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { asked, asks, episodeToggled, inScope } from "../src/scope-adding.ts";
import type { PartNumber, Scope } from "../src/types.ts";

// The cases the server's `Scope::includes` is tested on.
const includesCases: { scope: Scope; part: PartNumber; in: boolean }[] = JSON.parse(
  readFileSync(new URL("../../crates/bowerbird-core/src/scope-includes.cases.json", import.meta.url), "utf8"),
);

test("an episode asked for names only that episode", () => {
  assert.deepEqual(asked({ season: 3, number: 4 }), { future: false, selection: { seasons: [], parts: [{ season: 3, number: 4 }] } });
});

test("no Want or a canceled one asks again through the Add dialog", () => {
  assert.equal(asks({ state: "canceled" }), true);
  assert.equal(asks(null), true);
  assert.equal(asks({ state: "missing" }), false);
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
