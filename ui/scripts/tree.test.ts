// node --test scripts/
// #1861: a save names a list's item by its id when it has one (`entry_field`), so a dotted key reads it the same way.
import assert from "node:assert/strict";
import { test } from "node:test";
import { at, withAt } from "../src/tree.ts";

const library = { media_paths: [{ id: "films", path: "/srv/films" }, { id: "shows", path: "/srv/shows" }], rules: ["a", "b"] };

test("a list's item is found by its id, else by its index", () => {
  assert.equal(at(library, "media_paths.shows.path"), "/srv/shows");
  assert.equal(at(library, "media_paths.0.path"), "/srv/films");
  assert.equal(at(library, "rules.1"), "b");
  assert.equal(at(library, "media_paths.extra.path"), undefined);
});

test("a value set under an id changes that item only", () => {
  assert.deepEqual(withAt(library, "media_paths.shows.path", "/srv/series"), {
    ...library,
    media_paths: [{ id: "films", path: "/srv/films" }, { id: "shows", path: "/srv/series" }],
  });
});
