// pnpm check
// Design language rule 43: a field shows a bare number, its unit after it, and stores the served form.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Field } from "../src/types.ts";
import { GB, PERCENT, isLong, shownNumber, fittingLetter, fittingUnit, menuUnits, sizeUnit, spanUnit, storedOf, timeAmount, unitOf, frequencyUnit, unitTyped, unitWords, wordAfter, type Unit } from "../src/units.ts";
import { rateBytes, sizeBytes, sizePerBytes, spanSeconds } from "../src/words.ts";

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}) => ({ key, shape, default: null, example: null, maximum: null, fields: [], ...more }) as unknown as Field;
/** What a field shows for `stored`, and what it stores when that shown number is typed back. */
const roundTrip = (one: Field, stored: string) => {
  const unit = unitOf(one);
  assert.ok(unit, one.key);
  const shown = shownNumber(stored, unit);
  return { word: unit.word, shown, again: storedOf(shown, unit) };
};

test("a duration, a size and a rate show in the key's unit and store a value the server reads as before", () => {
  const span = roundTrip(field("schedules.ask_if_still_wanted_after", "span", { default: "12h" }), "90m");
  assert.deepEqual([span.word, span.shown], ["hrs", "1.5"]);
  assert.equal(spanSeconds(span.again ?? ""), 5_400);

  const rate = roundTrip(field("min", "rate", { default: "1.8GB/h" }), "700MB/h");
  assert.deepEqual([rate.word, rate.shown], ["GB/h", "0.7"]);
  assert.equal(rateBytes(rate.again ?? ""), 700e6);

  const size = roundTrip(field("security.max_partial_download", "size", { default: "100MB" }), "1.5GB");
  assert.deepEqual([size.word, size.shown], ["MB", "1500"]);
  assert.equal(sizeBytes(size.again ?? ""), 1.5e9);

  const most = field("cleanup.delete_at_most", "size_per", { default: "500GB/d" });
  const perDay = roundTrip(most, "1.5TB/d");
  assert.deepEqual([perDay.word, perDay.shown], ["GB per day", "1500"]);
  assert.equal(sizePerBytes(perDay.again ?? ""), 1.5e12);
  // A week's opens per week, and is not a day's.
  const perWeek = fittingUnit("2TB/w", unitOf(most) as Unit);
  assert.deepEqual([perWeek.word, shownNumber("2TB/w", perWeek), storedOf("3", perWeek)], ["TB per week", "2", "3TB/w"]);

  // A size with no key.
  assert.equal(shownNumber("700MB", GB), "0.7");
  assert.equal(sizeBytes(storedOf("0.7", GB) ?? ""), 700e6);

  const days = roundTrip(field("pruning.keep_activity", "span", { default: "30d" }), "30d");
  assert.deepEqual([days.word, days.shown, days.again], ["days", "30", "30d"]);

  const calls = roundTrip(field("rate_limit.calls", "frequency", { default: "10/m" }), "40/10s");
  assert.deepEqual([calls.word, calls.shown, calls.again], ["per min", "240", "240/m"]);

  const quota = roundTrip(field("tmdb.rate_limit.daily", "frequency", { example: "10/m" }), "1000/d");
  assert.deepEqual([quota.word, quota.shown, quota.again], ["per day", "1000", "1000/d"]);
});

test("text that is not a number stays as typed, so the field refuses it; empty stores nothing", () => {
  const unit = unitOf(field("schedules.ask_if_still_wanted_after", "span", { default: "12h" }));
  assert.ok(unit);
  for (const typed of ["abc", "-1", "1e3"]) assert.equal(spanSeconds(storedOf(typed, unit) ?? ""), null, typed);
  assert.equal(storedOf(" ", unit), undefined);
});

test("a value typed with its unit shows that unit once, as after a reload", () => {
  const cases: [string, Unit, string, string][] = [
    ["250MB", GB, "250", "MB"],
    ["300%", PERCENT, "300", "%"],
    ["1h30m", spanUnit("h"), "90", "mins"],
    [" 2TB/w ", unitOf(field("x", "size_per")) as Unit, "2", "TB per week"],
    ["96/h", frequencyUnit("m"), "96", "per hr"],
  ];
  for (const [typed, unit, text, word] of cases) {
    const own = unitTyped(typed, unit);
    assert.deepEqual([own?.text, own?.unit.word], [text, word], typed);
  }
  for (const typed of ["250", "abc", ""]) assert.equal(unitTyped(typed, GB), null, typed);
  const daily = unitOf(field("rate_limit.daily", "frequency")) as Unit;
  assert.deepEqual([unitTyped("40/m", daily), unitTyped("40/d", daily)?.text], [null, "40"], "a period the key does not take stays as typed");
});

test("an address or a path is long by its key, example or default, never by the text typed", () => {
  assert.equal(isLong(field("qbittorrent.username", "text", { example: "admin" })), false);
  assert.equal(isLong(field("qbittorrent.url", "text", { example: "http://qb:80" })), true);
  assert.equal(isLong(field("backup.folder", "text", { default: "/downloads" })), true);
  assert.equal(isLong(field("url", "text")), true);
  assert.equal(isLong(field("auth.oidc.client_id", "text")), false);
});

test("a duration shows in the largest menu unit that makes it whole", () => {
  const cases: [string, string, string, string][] = [
    ["3h", "d", "hrs", "3"],
    ["7d", "h", "days", "7"],
    ["90m", "d", "mins", "90"],
    ["36h", "d", "hrs", "36"],
    ["1d12h", "d", "hrs", "36"],
    ["1w", "h", "days", "7"],
    ["45s", "h", "secs", "45"],
    ["0s", "h", "hrs", "0"],
  ];
  for (const [stored, fallback, word, shown] of cases) {
    const unit = spanUnit(fittingLetter(stored, fallback));
    assert.deepEqual([unit.word, shownNumber(stored, unit)], [word, shown], stored);
  }
  // Typing a number under a picked unit stores that unit's Span.
  assert.equal(storedOf("3", spanUnit("h")), "3h");
});

test("a rate and a size open in the unit they are stored in, and store the unit picked", () => {
  const calls = frequencyUnit("m");
  const cases: [string, Unit, string, string][] = [
    ["96/h", calls, "per hr", "96"],
    ["1/m", calls, "per min", "1"],
    ["40/10s", calls, "per sec", "4"],
    ["15/10h", calls, "per hr", "1.5"],
    ["700MB/h", sizeUnit("GB", true), "MB/h", "700"],
    ["1.8GB/h", sizeUnit("GB", true), "GB/h", "1.8"],
    ["1.5TB", GB, "TB", "1.5"],
  ];
  for (const [stored, empty, word, shown] of cases) {
    const unit = fittingUnit(stored, empty);
    assert.deepEqual([unit.word, shownNumber(stored, unit)], [word, shown], stored);
  }
  assert.equal(fittingUnit("", calls).word, "per min");
  assert.deepEqual(menuUnits(calls).map((unit) => storedOf("96", unit)), ["96/d", "96/h", "96/m", "96/s"]);
  assert.deepEqual(menuUnits(GB).map((unit) => unit.word), ["TB", "GB", "MB"]);
});

test("a unit with no alternative has no menu: a percentage, and a limit the server takes in one period alone", () => {
  const quota = unitOf(field("rate_limit.daily", "frequency", { example: "10/m" }));
  assert.ok(quota);
  assert.deepEqual([quota.word, menuUnits(quota), menuUnits(PERCENT)], ["per day", [], []]);
  const limits = ["auth.password.tries", "auth.password.hourly_tries"].map((key) => unitOf(field(key, "frequency", { default: "10/m" })) as Unit);
  assert.deepEqual(limits.map((unit) => [unit.word, storedOf("20", unit), menuUnits(unit)]), [["per min", "20/m", []], ["per hr", "20/h", []]]);
});

test("a shown duration's unit is singular for 1 only", () => {
  assert.deepEqual([timeAmount(1, "d"), timeAmount(41, "s"), timeAmount(0, "h")], ["1 day", "41 secs", "0 hrs"]);
});

test("the unit after a field is singular when the field reads 1", () => {
  const days = spanUnit("d");
  assert.deepEqual(["1", " 1 ", "2", "1.5", ""].map((shown) => wordAfter(days, shown)), ["day", "day", "days", "days", "days"]);
  assert.equal(wordAfter(spanUnit("m"), "1"), "min");
  assert.equal(wordAfter(GB, "1"), GB.word);
});

test("every field with a unit offers the one list for its kind, in one order", () => {
  const words = (one: Field) => menuUnits(unitOf(one) as Unit).map((unit) => unit.word);
  for (const given of ["15m", "7d", "1h", "45s"]) assert.deepEqual(words(field("x", "span", { default: given })), ["days", "hrs", "mins", "secs"], given);
  for (const given of ["120/m", "96/h", "1/d"]) assert.deepEqual(words(field("x.calls", "frequency", { default: given })), ["per day", "per hr", "per min", "per sec"], given);
  for (const given of ["1.8GB/h", "700MB/h"]) assert.deepEqual(words(field("x", "rate", { default: given })), ["GB/h", "MB/h"], given);
  for (const given of ["500GB/d", "2TB/w"]) assert.deepEqual(words(field("x", "size_per", { default: given })), ["TB per day", "GB per day", "TB per week", "GB per week"], given);
  assert.equal(unitOf(field("x", "percent"))?.word, "%");
});

test("a read-only value has the word its number asks for", () => {
  assert.deepEqual([unitWords("1h", spanUnit("h")), unitWords("2h", spanUnit("h")), unitWords("10/m", frequencyUnit("m"))], ["1 hr", "2 hrs", "10 per min"]);
});
