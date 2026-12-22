// pnpm check
// BEHAVIORS.md 3.7: a Schedule retimes to any length of time from a minute to a year.
import assert from "node:assert/strict";
import { test } from "node:test";
import { A_NUMBER, everyError } from "../src/words.ts";
import { numbersIn } from "./numbers-in.ts";

test("a minute and up is a Schedule's time; less, or not a length of time, is refused", () => {
  for (const when of ["1m", "15m", "6h", "1d", "60s", "1w2d"]) assert.equal(everyError(when), undefined, when);
  const tooShort = everyError("59s");
  const tooLong = everyError("366d");
  assert.deepEqual([numbersIn(tooShort), numbersIn(tooLong)], [["1"], ["365"]]);
  for (const when of ["0s", "0", "-5m", "-1h", "00"]) assert.equal(everyError(when), tooShort, when);
  assert.equal(everyError("365d"), undefined);
  assert.equal(everyError("99999d"), tooLong);
  for (const when of ["", "6", "6 hours", "1.5h"]) assert.equal(everyError(when), A_NUMBER, when);
});
