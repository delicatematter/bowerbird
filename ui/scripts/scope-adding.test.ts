// pnpm check
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { asks, chosenStart, inScope, seasonToggled } from "../src/scope-adding.ts";
import type { PartNumber, Scope } from "../src/types.ts";

// The cases the server's `Scope::includes` is tested on.
const includesCases: { scope: Scope; part: PartNumber; in: boolean }[] = JSON.parse(
  readFileSync(new URL("../../crates/bowerbird-core/src/scope-includes.cases.json", import.meta.url), "utf8"),
);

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

test("turning a season on or off in the picker keeps the seasonless Parts", () => {
  const scope: Scope = { selection: { seasons: [2], seasonless: true }, future: false };
  const on = seasonToggled(scope, 1, true);
  assert.deepEqual(on.selection, { seasons: [1, 2], seasonless: true });
  assert.deepEqual(seasonToggled(on, 2, false).selection, { seasons: [1], seasonless: true });
});

test("Choose seasons starts from every season, without the specials", () => {
  const at = (season: number, number = 1) => ({ season, number });
  const all: Scope = { selection: "all", future: true };
  const episodes = [at(3), at(0), at(1), at(2), at(2, 2)];
  assert.deepEqual(chosenStart(all, episodes), { selection: { seasons: [1, 2, 3] }, future: true });
  assert.deepEqual(chosenStart({ ...all, specials: true }, episodes).selection, { seasons: [0, 1, 2, 3] });
});
