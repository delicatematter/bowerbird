// pnpm check
// What leaving a field changes waits for the press that left it.
import assert from "node:assert/strict";
import { test } from "node:test";
import { pressesOn, pressGate } from "../src/press.ts";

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

test("what is typed in a box counts for the button whose press left it", () => {
  const page = new EventTarget();
  const afterPress = pressesOn(page);
  let tags: string[] = [];
  let saved: string[] | undefined;
  page.addEventListener("click", () => (saved = tags));
  page.dispatchEvent(new Event("mousedown"));
  afterPress(() => (tags = ["bork"]));
  assert.deepEqual(tags, [], "nothing moves under the press");
  page.dispatchEvent(new Event("mouseup"));
  page.dispatchEvent(new Event("click"));
  assert.deepEqual(saved, ["bork"]);
});
