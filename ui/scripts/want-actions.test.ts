// Why a button of a Title's page is off: `node scripts/run.ts scripts/want-actions.test.ts`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { STATES } from "../src/states.ts";
import type { DatedPart, TitleSeason, WantState } from "../src/types.ts";
import { deleteOff, pickOff, searchOff, seasonPickOff, seasonSearchOff } from "../src/want-actions.ts";
import { KEEP_FIRST } from "../src/words.ts";

const NOW = Date.parse("2026-12-25T12:00:00Z");
const at = (state?: WantState, more: Partial<Parameters<typeof searchOff>[0]> = {}) => ({ marked: false, matched: true, state, locked: false, notSearched: null, planned: [], running: [], ...more });
const part = (state: DatedPart["state"], choosing = false, out = true) => ({ id: "part_1", state, choosing, out });
const season = (more: Partial<TitleSeason> = {}) => ({ season: 1, wanted: false, parts_available: 3, parts_out_all: 3, parts_processing: 0, parts_wanted: 0, first_out_date: "2020-01-01", ...more }) as TitleSeason;
const says = (state: keyof typeof STATES) => ({ text: STATES[state].word });

test("the page's Search is off with a reason: nothing wanted, a bar, a search running, not out, or locked", () => {
  const off = (its: ReturnType<typeof at>, parts = [part("available")], wanted = true) => searchOff(its, parts, wanted);
  assert.equal(off(at("missing"), [part("missing")]), undefined);
  assert.equal(off(at("choosing", { running: ["part_1"] }), [part("searching", true)]), undefined, "asking ends the wait");
  assert.equal(off(at(undefined, { planned: ["part_1"], locked: true })), undefined);
  const why = [
    off(at(), [part("skipped")], false),
    off(at("missing", { matched: false })),
    off(at("missing", { notSearched: "no_tracker" }), [part("missing")]),
    off(at("searching", { running: ["part_1"] }), [part("searching")]),
    off(at("unreleased"), [part("unreleased", false, false)]),
    off(at("available", { locked: true })),
  ];
  assert.ok(why.every(Boolean));
  assert.equal(new Set(why.map((one) => JSON.stringify(one))).size, why.length);
});

test("a season nobody wants can be searched and chosen for, whatever is held, once something is out", () => {
  const later = season({ parts_out_all: 0, first_out_date: "2027-03-01" });
  for (const state of [undefined, "canceled", "available"] as const) {
    const its = at(state, { notSearched: state === "canceled" ? "canceled" : null });
    for (const off of [seasonSearchOff(its, season(), false, NOW), seasonPickOff(its, season(), NOW)]) assert.equal(off, undefined, state);
    for (const off of [seasonSearchOff(its, later, false, NOW), seasonPickOff(its, later, NOW)]) assert.deepEqual(off, says("unreleased"));
  }
  assert.equal(seasonPickOff(at(), season({ season: 0, parts_out_all: 0 }), NOW), undefined, "Specials out count nowhere until wanted");
  assert.deepEqual(seasonPickOff(at(undefined, { notSearched: "no_tracker" }), season(), NOW), says("no_tracker"));
  assert.deepEqual(seasonPickOff(at("processing"), season({ wanted: true, parts_processing: 3 }), NOW), says("processing"));
});

test("a season's Search waits for its Save and its running search, and locked leaves it what is missing", () => {
  const parts = [part("searching")] as DatedPart[];
  assert.ok(seasonSearchOff(at(), season(), true, NOW));
  assert.ok(seasonSearchOff(at("searching", { running: ["part_1"] }), season({ wanted: true, parts }), false, NOW));
  assert.equal(seasonSearchOff(at("searching", { running: ["part_2"] }), season({ wanted: true, parts }), false, NOW), undefined, "another season's");
  assert.ok(seasonSearchOff(at("available", { locked: true }), season(), false, NOW));
  assert.equal(seasonSearchOff(at("available", { locked: true }), season({ parts_available: 2 }), false, NOW), undefined);
});

test("a film's Choose is off while canceled, moving, not out, or while a better file downloads", () => {
  const film = { out: true, moving: false, replacing: false };
  assert.equal(pickOff(at("available"), film), undefined);
  assert.deepEqual(pickOff(at("canceled", { notSearched: "canceled" }), film), says("canceled"));
  assert.deepEqual(pickOff(at(), { ...film, moving: true }), says("processing"));
  assert.deepEqual(pickOff(at(), { ...film, out: false }), says("unreleased"));
  assert.ok(pickOff(at(), { ...film, replacing: true }));
});

test("what is marked for cleanup offers no Search and no Choose until it is kept", () => {
  const film = { out: true, moving: false, replacing: false };
  const its = at("canceled", { marked: true, notSearched: "canceled" });
  const kept = at("available");
  const offs = (one: ReturnType<typeof at>) => [searchOff(one, [part("available")], true), pickOff(one, film), seasonSearchOff(one, season(), false, NOW), seasonPickOff(one, season(), NOW)];
  assert.deepEqual(offs(its), Array(4).fill({ text: KEEP_FIRST }));
  assert.deepEqual(searchOff(its, [], false), { text: KEEP_FIRST }, "a show with nothing wanted says why");
  assert.deepEqual(offs(kept), Array(4).fill(undefined));
});

test("a season's Delete is off with no files and in shadow", () => {
  assert.equal(deleteOff(season({ wanted: true }), false), undefined);
  assert.ok(deleteOff(season(), true));
  assert.notDeepEqual(deleteOff(season({ parts_available: 0 }), true), deleteOff(season(), true));
});
