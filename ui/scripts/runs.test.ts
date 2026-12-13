// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { runsOf } from "../src/runs.ts";

const key = (item: string) => (item.startsWith("-") ? undefined : item[0]);

test("consecutive items with one key fold; short runs and keyless items stand alone", () => {
  assert.deepEqual(runsOf(["a1", "a2", "a3", "b1", "-x", "a4", "a5"], key, 3), [
    ["a1", "a2", "a3"],
    ["b1"],
    ["-x"],
    ["a4"],
    ["a5"],
  ]);
});

test("a keyless item breaks a run", () => {
  assert.deepEqual(runsOf(["a1", "a2", "-x", "a3", "a4"], key, 2), [["a1", "a2"], ["-x"], ["a3", "a4"]]);
});
