// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { canAdd, pickAtOf } from "../src/release-pick.ts";

const chosen = (seasons: number[], parts: { season: number; number: number }[]) => ({
  selection: { seasons, parts },
  future: false,
});

test("a film, one season or one episode can be picked for; a whole show or more cannot", () => {
  assert.deepEqual(pickAtOf("film", { selection: "all", future: false }), {});
  assert.deepEqual(pickAtOf("show", chosen([2], [])), { season: 2 });
  assert.deepEqual(pickAtOf("show", chosen([], [{ season: 1, number: 4 }])), { season: 1, episode: 4 });
  assert.equal(pickAtOf("show", { selection: "all", future: true }), undefined);
  assert.equal(pickAtOf("show", chosen([1, 2], [])), undefined);
  assert.equal(pickAtOf("show", chosen([1], [{ season: 2, number: 1 }])), undefined);
  assert.equal(pickAtOf("show", chosen([], [])), undefined);
});

test("Add stays off while Pick release has no Release", () => {
  assert.equal(canAdd("best", undefined), true);
  assert.equal(canAdd("pick", undefined), false);
  assert.equal(canAdd("pick", "Some.Film.2018.1080p.WEB-DL-X"), true);
});
