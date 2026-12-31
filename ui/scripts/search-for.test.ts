// pnpm check
// A Tracker page's Films, Shows and Tags, as they read and write `search_for`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { readSearchFor, searchForRefusal, writeSearchFor } from "../src/search-for.ts";

const BOTH = ["film", "show"];

test("no rule reads as every kind the adapter searches, and writes back as no rule", () => {
  assert.deepEqual(readSearchFor(undefined, BOTH), { on: ["film", "show"] });
  assert.deepEqual(readSearchFor([], ["show"]), { on: ["show"] });
  assert.equal(writeSearchFor({ on: ["show"] }, ["show"]), undefined);
});

test("one kind off, and one tag list for both kinds, read back as written", () => {
  for (const said of [{ on: ["film" as const] }, { on: ["film" as const, "show" as const], tags: ["anime"] }, { on: ["show" as const], tags: [] }])
    assert.deepEqual(readSearchFor(writeSearchFor(said, BOTH), BOTH), said);
});

test("rules the Switches cannot say are left alone", () => {
  assert.equal(readSearchFor([{ kind: "film" }, { kind: "show", tags: ["anime"] }], BOTH), undefined);
  assert.equal(readSearchFor([{ kind: "show", tags: ["kids"] }, { kind: "show", tags: ["anime"] }], BOTH), undefined);
  assert.deepEqual(readSearchFor([{ kind: "film", tags: ["a", "b"] }, { kind: "show", tags: ["b", "a"] }], BOTH)?.on, ["film", "show"]);
});

test("both kinds off, or tags with none given, are refused", () => {
  const off = readSearchFor(writeSearchFor({ on: [] }, BOTH), BOTH);
  assert.deepEqual(off, { on: [] });
  assert.ok(off && searchForRefusal(off, BOTH));
  assert.notEqual(searchForRefusal(off, ["show"]), searchForRefusal(off, BOTH), "only what the adapter serves is asked for");
  assert.ok(searchForRefusal({ on: ["show"], tags: [] }, BOTH));
  assert.equal(searchForRefusal({ on: ["show"], tags: ["anime"] }, BOTH), undefined);
});
