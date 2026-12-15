// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { alternate, knownPath, merge, parse } from "../src/search-results.ts";
import type { Found, Kind, Known } from "../src/types.ts";

const found = (name: string, kind: Kind = "film", tmdb_id: number | null = null, known: Partial<Known> | null = null): Found => ({
  title: {
    name,
    kind,
    year: 2001,
    ids: { tmdb_id, tvdb_id: null, imdb_id: null },
    facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] },
    parts: [],
    status: null,
  },
  known: known && { title_id: "title_1", want_id: null, held: false, gone: false, want_state: null, ...known },
});

const names = (rows: { result: Found }[]) => rows.map((row) => row.result.title.name);

test("a trailing year narrows the search; a year alone or inside the name does not", () => {
  assert.deepEqual(parse("  Alpha Bravo 2001 "), { name: "Alpha Bravo", year: 2001 });
  assert.deepEqual(parse("2001"), { name: "2001" });
  assert.deepEqual(parse("Alpha 2001 Bravo"), { name: "Alpha 2001 Bravo" });
});

test("what Bowerbird knows comes first, then the source's other titles", () => {
  const local = [found("Alpha Two", "film", 2, { held: true })];
  const rows = merge(local, [found("Alpha One", "film", 1), found("Alpha Two", "film", 2), found("Alpha", "show", 3)]);
  assert.deepEqual(names(rows), ["Alpha Two", "Alpha One", "Alpha"]);
  assert.deepEqual(
    rows.map((row) => row.from),
    ["both", "metadata", "metadata"],
  );
  assert.equal(rows[0]?.result.known?.held, true, "the source's answer keeps what Bowerbird knows");
});

test("a Title not matched yet is the source's result of the same Kind, name and year", () => {
  const rows = merge([found("Alpha: Bravo", "film", null, { want_id: "want_1" })], [found("Alpha Bravo", "film", 7)]);
  assert.equal(rows.length, 1);
  assert.equal(rows[0]?.result.known?.want_id, "want_1");
  assert.equal(merge([found("Alpha", "film")], [found("Alpha", "show", 7)]).length, 2, "another Kind is another title");
});

test("the best film and the best show lead, up to eight", () => {
  const films = ["F1", "F2", "F3", "F4", "F5"].map((name) => found(name, "film"));
  const shows = ["S1", "S2", "S3", "S4", "S5"].map((name) => found(name, "show"));
  assert.deepEqual(
    alternate([films, shows]).map((found) => found.title.name),
    ["F1", "S1", "F2", "S2", "F3", "S3", "F4", "S4"],
  );
});

test("one you have opens its page, one you asked for its Want, any other the add dialog", () => {
  const known = (held: boolean, want_id: string | null) =>
    ({ title_id: "title_1", want_id, held, gone: false, want_state: null }) as Known;
  assert.equal(knownPath(known(true, null)), "/titles/title_1");
  assert.equal(knownPath(known(true, "want_1")), "/titles/title_1");
  assert.equal(knownPath(known(false, "want_1")), "/wants/want_1");
  assert.equal(knownPath(known(false, null)), undefined);
});
