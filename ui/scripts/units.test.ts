// pnpm check
// Design language rule 43: a field shows a bare number in its key's one unit and stores the served form.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Field } from "../src/types.ts";
import { digitsOf, GB, shownNumber, storedOf, unitOf } from "../src/units.ts";
import { rateBytes, sizeBytes, spanSeconds } from "../src/words.ts";

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}) => ({ key, shape, default: null, example: null, maximum: null, fields: [], ...more }) as unknown as Field;
/** What a field shows for `stored`, and what it stores when that shown number is typed back. */
const roundTrip = (one: Field, stored: string) => {
  const unit = unitOf(one);
  assert.ok(unit, one.key);
  const shown = shownNumber(stored, unit);
  return { word: unit.word, shown, again: storedOf(shown, unit) };
};

// Mutation: the unit taken from the stored value instead of the built-in one, or `stored` writing the number bare.
test("a duration, a size and a rate show in the key's unit and store a value the server reads as before", () => {
  const span = roundTrip(field("wants.ask_after", "span", { default: "12h" }), "90m");
  assert.deepEqual([span.word, span.shown], ["h", "1.5"]);
  assert.equal(spanSeconds(span.again ?? ""), 5_400);

  const rate = roundTrip(field("min", "rate", { default: "1.8GB/h" }), "700MB/h");
  assert.deepEqual([rate.word, rate.shown], ["GB/h", "0.7"]);
  assert.equal(rateBytes(rate.again ?? ""), 700e6);

  // The Profile Check's size: no key, so GB by hand.
  assert.equal(shownNumber("700MB", GB), "0.7");
  assert.equal(sizeBytes(storedOf("0.7", GB) ?? ""), 700e6);

  const days = roundTrip(field("retention.events", "span", { default: "30d" }), "30d");
  assert.deepEqual([days.word, days.shown, days.again], ["d", "30", "30d"]);

  const calls = roundTrip(field("rate_limit.calls", "frequency", { default: "10/m" }), "40/10s");
  assert.deepEqual([calls.word, calls.shown, calls.again], ["/min", "240", "240/m"]);

  // Mutation: the quota taking the shape's per-minute example.
  const quota = roundTrip(field("tmdb.rate_limit.quota", "frequency", { example: "10/m" }), "1000/d");
  assert.deepEqual([quota.word, quota.shown, quota.again], ["/d", "1000", "1000/d"]);
});

test("text that is not a number stays as typed, so the field refuses it; empty stores nothing", () => {
  const unit = unitOf(field("wants.ask_after", "span", { default: "12h" }));
  assert.ok(unit);
  for (const typed of ["abc", "-1", "1e3"]) assert.equal(spanSeconds(storedOf(typed, unit) ?? ""), null, typed);
  assert.equal(storedOf(" ", unit), undefined);
});

// Mutation: `digitsOf` returning one width for every field.
test("a field is as wide as its expected value, in a few steps", () => {
  assert.equal(digitsOf(field("retention.events", "span", { default: "30d" }), unitOf(field("retention.events", "span", { default: "30d" }))), 4);
  assert.equal(digitsOf(field("serve.port", "integer", { default: 9090, maximum: 65535 }), undefined), 6);
  assert.equal(digitsOf(field("max_bytes", "integer", { maximum: 18446744073709552000 }), undefined), 10);
});
