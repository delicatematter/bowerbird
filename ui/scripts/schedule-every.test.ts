// pnpm test
// BEHAVIORS.md 3.7: a Schedule retimes to any length of time from a minute to a year.
import assert from "node:assert/strict";
import { test } from "node:test";
import { everyError, spanError } from "../src/words.ts";

test("a minute and up is a Schedule's time; less, or not a length of time, is refused", () => {
  for (const when of ["1m", "15m", "6h", "1d", "60s", "1w2d"]) assert.equal(everyError(when), undefined, when);
  assert.equal(everyError("59s"), "At least 1m");
  assert.equal(everyError("0s"), "At least 1m");
  for (const when of ["0", "-5m", "-1h", "00"]) assert.equal(everyError(when), "At least 1m", when);
  assert.equal(everyError("365d"), undefined);
  assert.equal(everyError("366d"), "At most 365d");
  assert.equal(everyError("99999d"), "At most 365d");
  for (const when of ["", "6", "6 hours", "1.5h"]) assert.equal(everyError(when), spanError(when), when);
});
