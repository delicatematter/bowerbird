// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { movedPast, ruleOf, tagSuggestions } from "../src/placement-rules.ts";

// #2518: a card moves past its neighbor in its column; Media paths of other columns between them stay put.
test("a Media path moved past another lands just before or just after it", () => {
  const order = ["standup", "series", "movies", "kids"];
  assert.deepEqual(movedPast(order, "movies", "standup", -1), ["movies", "standup", "series", "kids"]);
  assert.deepEqual(movedPast(order, "standup", "movies", 1), ["series", "movies", "standup", "kids"]);
});

test("a rule of film and comedy saves as Config writes it", () => {
  assert.deepEqual(ruleOf("film", "Comedy"), { kind: "film", tags: ["comedy"] });
});

test("typed Tags are split, normalized and kept once", () => {
  assert.deepEqual(ruleOf("film", " comedy, Horror  comedy "), { kind: "film", tags: ["comedy", "horror"] });
  assert.deepEqual(ruleOf("show", " , "), { kind: "show" });
});

test("suggestions keep what is typed and skip Tags already in it", () => {
  assert.deepEqual(tagSuggestions("comedy h", ["comedy", "horror", "history", "film"]), ["comedy horror", "comedy history"]);
});
