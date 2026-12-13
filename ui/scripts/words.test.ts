// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { newestFirst } from "../src/words.ts";

test("seasons newest first, an unnumbered group after them, Specials last", () => {
  const seasons = [0, 1, null, 3, 2].map((season) => ({ season }));
  assert.deepEqual(
    newestFirst(seasons).map((group) => group.season),
    [3, 2, 1, null, 0],
  );
});
