// pnpm check
// `rate_limit`'s rows: emptying them all removes it, and with any filled, calls and burst are required.
import assert from "node:assert/strict";
import { test } from "node:test";
import { mustGive } from "../src/field-marks.ts";
import { isSet, limitField, withLimit } from "../src/rate-limit.ts";
import type { Field } from "../src/types.ts";

const own = { calls: "1/m", at_once: 1, daily: null };
const calls = { key: "rate_limit.calls", shape: "frequency", required: true, nullable: false, default: null, pinned: null, example: "10/m" } as unknown as Field;

test("the limit goes with its last value; one left keeps it set", () => {
  const noCalls = withLimit(own, own, "calls", undefined);
  assert.deepEqual(noCalls, { at_once: 1 });
  assert.equal(isSet(noCalls), true);
  assert.equal(withLimit(noCalls, own, "at_once", null), undefined);
});

test("a limit back at what is saved is no change, a null quota included; so is one typed and emptied again", () => {
  assert.equal(withLimit({ at_once: 1 }, own, "calls", "1/m"), own);
  assert.equal(withLimit(withLimit(undefined, undefined, "at_once", 3), undefined, "at_once", null), undefined);
});

test("calls is required only while a limit is set; empty, it shows the limit that applies", () => {
  assert.equal(mustGive(limitField(calls, true)), true);
  const empty = limitField(calls, false, { calls: "150/h", at_once: 5 });
  assert.equal(mustGive(empty), false);
  assert.equal(empty.example, "150/h");
  const quota = { ...calls, key: "rate_limit.daily", required: false, nullable: true };
  assert.equal(limitField(quota, true).example, null, "an example would read as a quota");
});
