// node --test scripts/
// #1218: a Media path saved from its dialog lands in the Library's list.
import assert from "node:assert/strict";
import { test } from "node:test";
import { put } from "../src/placement-rules.ts";

const library = [
  { id: "standup", path: "/media/standup" },
  { id: "films", path: "/media/films" },
];

test("adding a Media path puts it first and leaves the others as they were", () => {
  assert.deepEqual(put(library, { id: "archive", path: "/media/archive" }), [
    { id: "archive", path: "/media/archive" },
    ...library,
  ]);
});

test("saving an edited Media path keeps its place", () => {
  assert.deepEqual(put(library, { id: "standup", path: "/media/comedy" }), [
    { id: "standup", path: "/media/comedy" },
    { id: "films", path: "/media/films" },
  ]);
  assert.deepEqual(put(library, { id: "films", path: "/media/movies" }).map((entry) => entry.id), ["standup", "films"]);
});
