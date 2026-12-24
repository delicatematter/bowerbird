// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { trackersFailing, type TrackerNow } from "../src/tracker-confirm.ts";

const one = (id: string, state: TrackerNow["state"], prowlarr = false): TrackerNow => ({ id, name: id, state, prowlarr });

/** Who was asked and who failed, where `down` does not answer. */
async function asked(trackers: TrackerNow[], ...down: string[]) {
  const calls: string[] = [];
  const failing = await trackersFailing(trackers, async (id) => {
    calls.push(id);
    return down.includes(id) ? "no answer" : undefined;
  });
  return [calls, failing.map(({ name }) => name)];
}

test("each of a person's own Trackers not Working yet is asked, and one that fails holds Next", async () => {
  assert.deepEqual(await asked([one("a", "working"), one("b", "failing"), one("c", "down"), one("d", "off")], "b"), [["b", "c"], ["b"]]);
});

test("of a Prowlarr's Trackers one that works is enough", async () => {
  const theirs = ["a", "b", "c"].map((id) => one(id, "down", true));
  assert.deepEqual(await asked(theirs, "a"), [["a", "b"], []]);
  assert.deepEqual(await asked([...theirs, one("d", "working", true)]), [[], []], "one works already");
  assert.deepEqual(await asked(theirs, "a", "b", "c"), [["a", "b", "c"], ["a", "b", "c"]]);
  assert.deepEqual(await asked([one("own", "down"), ...theirs], "own"), [["own", "a"], ["own"]]);
});
