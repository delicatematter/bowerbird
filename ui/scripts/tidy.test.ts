// How the Tidy page words and adds up its lists. Run by scripts/run.ts under node --test, from pnpm check. BEHAVIORS 8.50, 8.51, 8.53.
import assert from "node:assert/strict";
import { test } from "node:test";
import { testsOf, valueWord, withFact } from "../src/tag-rules.ts";
import { agoWords, filledRule, goesWords, isWholeRule, roomRows, unusedWords } from "../src/tidy.ts";
import type { RoomTitle, TidySettings, ToDelete } from "../src/types.ts";
import { ageUnit } from "../src/units.ts";

const NOW = Date.parse("2026-12-26T12:00:00Z");
const daysAgo = (days: number) => new Date(NOW - days * 86_400_000).toISOString();
const title = (over: Partial<ToDelete> = {}): ToDelete => ({ title_id: "title_a", kind: "film", name: "A", year: 2020, bytes: 1, watched: "never", watched_at: null, arrived_at: null, deleting: false, since: daysAgo(1), frees: "space", ...over });
const room = (name: string, bytes: number, recommended: boolean): RoomTitle => ({ ...title(), title_id: `title_${name}`, name, bytes, recommended });
const LIMIT: TidySettings = { limit_size: "50GB", limit_titles: null, limit_every: "week" };

test("a time long gone is said in the one unit that fits it", () => {
  const said = [0, 1, 13, 14, 59, 60, 480, 729, 730].map((days) => agoWords(daysAgo(days), NOW));
  assert.deepEqual(said, ["today", "1 day ago", "13 days ago", "2 weeks ago", "8 weeks ago", "2 months ago", "16 months ago", "24 months ago", "2 years ago"]);
});

test("unread plays are never said to be none", () => {
  const arrived_at = daysAgo(90);
  assert.ok(unusedWords(title({ watched: "never", arrived_at }), NOW).startsWith("Never"));
  assert.ok(!unusedWords(title({ watched: null, arrived_at }), NOW).includes("Never"));
});

test("only a rule that deletes by itself gives a day or a wait", () => {
  const due = title({ deletes_at: daysAgo(-3) });
  assert.equal(goesWords(due, "asks_first", LIMIT).words, "");
  assert.notEqual(goesWords(due, "by_itself", LIMIT).words, "");
  const over = goesWords(title({ over_limit: true }), "by_itself", LIMIT).words;
  const unlimited = goesWords(title(), "by_itself", { ...LIMIT, limit_size: null }).words;
  assert.match(over, /50 GB/);
  assert.notEqual(unlimited, "");
  assert.ok(goesWords(title({ frees: "seeding", deletes_at: daysAgo(-3) }), "by_itself", LIMIT).info, "seeding comes first");
});

test("Make room adds up the ticked rows alone, the recommended first", () => {
  const titles = [room("a", 5, true), room("b", 7, false), room("c", 3, true)];
  const shown = (on: (one: RoomTitle) => boolean) => roomRows(titles, on).map((row) => [row.title.name, row.adds]);
  assert.deepEqual(shown((one) => one.recommended), [["a", 5], ["c", 8], ["b", undefined]]);
  assert.deepEqual(shown((one) => one.name !== "a"), [["a", undefined], ["c", 3], ["b", 10]]);
});

test("a condition on the Library itself takes the tests and values its rule file holds", () => {
  assert.deepEqual(["arrived", "size", "watched", "watched_by"].map(testsOf), [["over"], ["from", "to"], ["is"], ["is"]]);
  assert.deepEqual(withFact({ fact: "genre", test: "is", values: ["War"] }, "arrived"), { fact: "arrived", test: "over", values: [] });
  assert.deepEqual([ageUnit("y").stored(1), ageUnit("o").stored(6), ageUnit("o").number("6 months"), ageUnit("y").number("6 months")], ["1 year", "6 months", 6, null]);
  assert.equal(valueWord("size", "60GB", [], []), "60 GB");
});

test("a rule with a blank condition is not asked about", () => {
  const whole = filledRule({ name: "A", conditions: [{ fact: "watched", test: "is", values: ["never"] }] });
  assert.ok(isWholeRule(whole));
  assert.ok(!isWholeRule({ ...whole, conditions: [...whole.conditions, { fact: "size", test: "from", values: [] }] }));
  assert.ok(!isWholeRule(filledRule({ name: "A" })));
});
