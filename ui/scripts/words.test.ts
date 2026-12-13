// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { configItemWords, newestFirst } from "../src/words.ts";

test("seasons newest first, an unnumbered group after them, Specials last", () => {
  const seasons = [0, 1, null, 3, 2].map((season) => ({ season }));
  assert.deepEqual(
    newestFirst(seasons).map((group) => group.season),
    [3, 2, 1, null, 0],
  );
});

test("the one Library is named once; other Config items by kind and id", () => {
  assert.equal(configItemWords("library", "library"), "Library");
  assert.equal(configItemWords("profile", "hd"), "Profile hd");
});
