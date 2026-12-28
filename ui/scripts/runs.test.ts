// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { runsOf } from "../src/runs.ts";
import { titleRunLabel } from "../src/words.ts";
import { numbersIn } from "./numbers-in.ts";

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

test("a first scan's matches fold into one line, with the needs-a-pick lines among them", () => {
  const events: { name: string; id: string; change: string }[] = [];
  for (let n = 0; n < 485; n++) {
    events.push({ name: "title.match_updated", id: `title_${n}`, change: "matched" });
    if (n % 40 === 0) events.push({ name: "title.match_updated", id: `pick_${n}`, change: "needs a match" });
  }
  const runs = runsOf(events, (event) => event.name, 3);
  assert.equal(runs.length, 1);
  assert.deepEqual(numbersIn(titleRunLabel(runs[0] ?? [])), ["485", "13"]);
  assert.deepEqual(numbersIn(titleRunLabel(events.filter((event) => event.change === "matched"))), ["485"]);
  const twice = [{ id: "a", change: "renamed from B" }, { id: "a", change: "follow on" }];
  assert.deepEqual(numbersIn(titleRunLabel(twice)), ["1"], "one Title changed twice");
});
