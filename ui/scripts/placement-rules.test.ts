// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { catchAlls, moved, ruleOf, tagSuggestions } from "../src/placement-rules.ts";

test("moving the second Media path up swaps the first two", () => {
  assert.deepEqual(moved(["movies", "standup", "series"], 1, -1), ["standup", "movies", "series"]);
});

test("a rule of film and comedy saves as Config writes it", () => {
  assert.deepEqual(ruleOf("film", "Comedy"), { kind: "film", tags: ["comedy"] });
});

test("typed Tags are split, normalized and kept once", () => {
  assert.deepEqual(ruleOf("film", " comedy, Horror  comedy "), { kind: "film", tags: ["comedy", "horror"] });
  assert.deepEqual(ruleOf("show", " , "), { kind: "show" });
});

const config = [
  { id: "comedy-horror", placement: [{ kind: "film" as const, tags: ["comedy", "horror"] }] },
  { id: "anime", placement: [{ kind: "show" as const, tags: ["anime"] }] },
  { id: "movies", placement: [{ kind: "film" as const }] },
  { id: "archive", placement: [{ kind: "film" as const }] },
];

test("a Kind's catch-all is the first Media path whose rule names it alone", () => {
  assert.equal(catchAlls(config).film, "movies");
});

test("a Library with no rule for every show has no catch-all for shows", () => {
  assert.equal(catchAlls(config).show, undefined);
});

test("suggestions keep what is typed and skip Tags already in it", () => {
  assert.deepEqual(tagSuggestions("comedy h", ["comedy", "horror", "history", "film"]), ["comedy horror", "comedy history"]);
});
