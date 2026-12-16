// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { apart, knownPath, merge, parse } from "../src/search-results.ts";
import type { Found, Kind, Known, PartMetadata } from "../src/types.ts";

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
  known: known && { title_id: "title_1", want_id: null, held: false, gone: false, want_state: null, ask_again: null, ...known },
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

test("rows of one Kind, name and year tell themselves apart by a fact", () => {
  const film = (tmdb_id: number, minutes: number | null): Found => {
    const one = found("Harbor Lights", "film", tmdb_id);
    return { ...one, title: { ...one.title, parts: [{ running_minutes: minutes } as PartMetadata] } };
  };
  const show = found("Harbor Lights", "show", 3);
  const rows = merge([film(1, 128), film(2, 22), show], [film(4, null), found("Harbor", "film", 5)]);
  const facts = apart(rows);
  assert.deepEqual(
    rows.map((row) => facts.get(row.key)),
    ["2 h 8 min", "22 min", undefined, undefined, undefined],
    "a show and another name share nothing",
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
