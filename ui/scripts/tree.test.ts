// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { at, followed, withAt } from "../src/tree.ts";

// A Profile file whose Level 2 holds an unknown key (#709).
const original = { levels: [{ size: 1 }, { size: 2, old_size: 9 }] };
const key = "levels.1.old_size";
const without = (tree: unknown, index: number) => {
  const levels = at(tree, "levels") as unknown[];
  return withAt(tree, "levels", levels.filter((_, i) => i !== index));
};

test("an earlier item removed: the key follows its item and stays", () => {
  const item = without(original, 0);
  const now = followed(original, item, key);
  assert.equal(now, "levels.0.old_size");
  assert.equal(at(item, now), 9);
});

test("the key's item edited, then an earlier one removed: still followed", () => {
  const item = without(withAt(original, "levels.1.size", 3), 0);
  assert.equal(followed(original, item, key), "levels.0.old_size");
});

test("its own item removed: the key goes with it", () => {
  assert.equal(followed(original, without(original, 1), key), undefined);
});

test("the key removed: removed where it is, and Undo puts it back", () => {
  const moved = without(original, 0);
  const item = withAt(moved, "levels.0.old_size", undefined);
  const now = followed(original, item, key);
  assert.equal(now, "levels.0.old_size");
  assert.equal(at(item, now), undefined);
  assert.equal(at(withAt(item, now, at(original, key)), now), 9);
});

test("no list on the way: the key is itself", () => {
  assert.equal(followed({ a: { b: 1 } }, { a: { b: 2 } }, "a.b"), "a.b");
});

test("a re-read after an edit: followed against the Draft's own original, not the new read", () => {
  const file = JSON.stringify(original);
  const base = JSON.parse(file);
  const item = withAt(base, "levels.0.size", 5);
  // What a quiet reload hands the panel; nothing in the Draft descends from it.
  assert.equal(followed(JSON.parse(file), item, key), undefined);
  assert.equal(followed(base, item, key), key);
});
