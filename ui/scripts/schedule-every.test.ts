// node --test scripts/
// BEHAVIOURS.md 3.7: a Schedule retimes to any length of time from a minute up.
import assert from "node:assert/strict";
import { test } from "node:test";
import { everyError } from "../src/words.ts";

test("a minute and up is a Schedule's time; less, or not a length of time, is refused", () => {
  for (const when of ["1m", "15m", "6h", "1d", "60s", "1w2d"]) assert.equal(everyError(when), undefined, when);
  assert.equal(everyError("59s"), "At least 1m");
  assert.equal(everyError("0s"), "At least 1m");
  for (const when of ["", "6", "6 hours", "1.5h"]) assert.equal(everyError(when), "A length of time, like 1w2d, 6h or 90s", when);
});
