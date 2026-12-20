// pnpm check
// BEHAVIORS.md 3.7: a Schedule retimes to any length of time from a minute to a year.
import assert from "node:assert/strict";
import { test } from "node:test";
import { A_NUMBER, everyError } from "../src/words.ts";

test("a minute and up is a Schedule's time; less, or not a length of time, is refused", () => {
  for (const when of ["1m", "15m", "6h", "1d", "60s", "1w2d"]) assert.equal(everyError(when), undefined, when);
  assert.equal(everyError("59s"), "At least 1 min");
  assert.equal(everyError("0s"), "At least 1 min");
  for (const when of ["0", "-5m", "-1h", "00"]) assert.equal(everyError(when), "At least 1 min", when);
  assert.equal(everyError("365d"), undefined);
  assert.equal(everyError("366d"), "At most 365 days");
  assert.equal(everyError("99999d"), "At most 365 days");
  for (const when of ["", "6", "6 hours", "1.5h"]) assert.equal(everyError(when), A_NUMBER, when);
});
