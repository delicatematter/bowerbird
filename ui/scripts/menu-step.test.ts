// Where a key moves in a menu drawn by the page. Run by scripts/run.ts under node --test, from pnpm check.
import assert from "node:assert/strict";
import { test } from "node:test";
import { menuStep } from "../src/menu-step.ts";

const WORDS = ["Kind", "Genre", "Year", "Genre or Keyword"];

test("arrows stop at the ends", () => {
  assert.equal(menuStep("ArrowDown", -1, WORDS), 0);
  assert.equal(menuStep("ArrowDown", 3, WORDS), 3);
  assert.equal(menuStep("ArrowUp", 2, WORDS), 1);
  assert.equal(menuStep("ArrowUp", 0, WORDS), 0);
  assert.equal(menuStep("ArrowUp", -1, WORDS), 0);
  assert.equal(menuStep("Home", 2, WORDS), 0);
  assert.equal(menuStep("End", 0, WORDS), 3);
});

test("a letter goes to the next word it starts, round the end", () => {
  assert.equal(menuStep("g", -1, WORDS), 1);
  assert.equal(menuStep("G", 1, WORDS), 3);
  assert.equal(menuStep("g", 3, WORDS), 1);
  assert.equal(menuStep("y", 2, WORDS), 2);
  assert.equal(menuStep("x", 0, WORDS), undefined);
});

test("any other key moves nothing", () => {
  for (const key of ["Tab", "Enter", "Escape", " ", "Shift"]) assert.equal(menuStep(key, 0, WORDS), undefined);
});
