// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { addedWith, canAdd, listedOf, pickAtOf, pickAtParts } from "../src/release-pick.ts";

const chosen = (seasons: number[], parts: { season: number; number: number }[]) => ({
  selection: { seasons, parts },
  future: false,
});
const film = (out: boolean) => [{ season: null, number: null, out }];
const episodes = [
  { season: 1, number: 1, out: true },
  { season: 1, number: 2, out: true },
  { season: 2, number: 1, out: false },
];

test("a film, one season or one episode can be picked for; a whole show or more cannot", () => {
  assert.deepEqual(pickAtOf("film", { selection: "all", future: false }, film(true)), {});
  assert.deepEqual(pickAtOf("show", chosen([1], []), episodes), { season: 1 });
  assert.deepEqual(pickAtOf("show", chosen([], [{ season: 1, number: 2 }]), episodes), { season: 1, episode: 2 });
  assert.equal(pickAtOf("show", { selection: "all", future: true }, episodes), undefined);
  assert.equal(pickAtOf("show", chosen([1, 2], []), episodes), undefined);
  assert.equal(pickAtOf("show", chosen([1], [{ season: 2, number: 1 }]), episodes), undefined);
  assert.equal(pickAtOf("show", chosen([], []), episodes), undefined);
});

test("a file's Parts pick at their episode, their one season, or the whole Title", () => {
  assert.deepEqual(pickAtParts(film(true)), {});
  assert.deepEqual(pickAtParts(episodes.slice(1, 2)), { season: 1, episode: 2 });
  assert.deepEqual(pickAtParts(episodes.slice(0, 2)), { season: 1 });
  assert.deepEqual(pickAtParts(episodes), {});
});

// Mutation: pickAtOf ignores `out`: each line below answers a PickAt.
test("Pick release is off for what is not out", () => {
  assert.equal(pickAtOf("film", { selection: "all", future: false }, film(false)), undefined);
  assert.equal(pickAtOf("film", { selection: "all", future: false }, []), undefined);
  assert.equal(pickAtOf("show", chosen([2], []), episodes), undefined);
  assert.equal(pickAtOf("show", chosen([], [{ season: 2, number: 1 }]), episodes), undefined);
  assert.equal(pickAtOf("show", chosen([3], []), episodes), undefined, "a season with no episodes yet");
});

const ready = (...pickable: boolean[]) => listedOf({ status: "ready", releases: pickable.map((one) => ({ pickable: one })) });

// Replaces #1499's "Add stays off while Pick release has no Release", which held Add off with nothing
// found: with nothing to pick, the Want is added on Best release.
// Mutation: addedWith keeps "pick" with nothing listed: Add stays off and the add is not on Best release.
test("with nothing to pick, Pick release falls back to Best release and Add works", () => {
  for (const nothing of [ready(), ready(false), listedOf({ status: "failed" })]) {
    assert.equal(nothing, "nothing");
    assert.equal(addedWith("pick", nothing), "best");
    assert.equal(canAdd("pick", nothing, undefined), true);
  }
});

test("Add waits only while Releases are listed, or coming, and none is picked", () => {
  const some = ready(false, true);
  assert.equal(some, "some");
  assert.equal(canAdd("best", some, undefined), true);
  assert.equal(canAdd("pick", some, undefined), false);
  assert.equal(canAdd("pick", some, "Some.Film.2018.1080p.WEB-DL-X"), true);
  assert.equal(addedWith("pick", some), "pick");
  const loading = listedOf({ status: "loading" });
  assert.equal(canAdd("pick", loading, undefined), false);
  assert.equal(canAdd("best", loading, undefined), true);
});
