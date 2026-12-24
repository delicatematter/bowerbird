// pnpm check
// What leaving a field changes waits for the press that left it.
import assert from "node:assert/strict";
import { test } from "node:test";
import { pressGate } from "../src/press.ts";

test("a change waits for the end of a press, runs once, and at once with no press", () => {
  const gate = pressGate();
  const ran: string[] = [];
  gate.after(() => ran.push("by key"));
  assert.deepEqual(ran, ["by key"]);
  gate.down();
  gate.after(() => ran.push("first"));
  gate.after(() => ran.push("second"));
  assert.deepEqual(ran, ["by key"]);
  gate.up();
  gate.up();
  assert.deepEqual(ran, ["by key", "first", "second"]);
  gate.after(() => ran.push("after"));
  assert.deepEqual(ran, ["by key", "first", "second", "after"]);
});
