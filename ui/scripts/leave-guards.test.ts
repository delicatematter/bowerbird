// pnpm check
// Two unsaved forms on one page: leaving asks while either is unsaved, whichever is saved first.
import assert from "node:assert/strict";
import { test } from "node:test";
import { leaveGuards } from "../src/leave-guards.ts";

test("a page is held until its last form is saved, in any order", () => {
  for (const order of [[0, 1], [1, 0]]) {
    const guards = leaveGuards();
    const release = [guards.add(() => false), guards.add(() => false)];
    const go = () => undefined;
    assert.equal(guards.ask(go), false);
    release[order[0]]();
    assert.deepEqual([guards.any(), guards.ask(go)], [true, false]);
    release[order[1]]();
    assert.deepEqual([guards.any(), guards.ask(go)], [false, true]);
  }
});
