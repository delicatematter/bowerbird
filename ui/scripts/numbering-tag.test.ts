// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { numberingBox } from "../src/numbering-tag.ts";

const lookup = (tags: string[], suggested_tags: string[]) => ({ tags, suggested_tags });

test("a Numbering Tag's switch starts as title_lookup suggests, follows the person, and stays on once the Title has it", () => {
  for (const tag of ["daily", "anime"]) {
    assert.deepEqual(numberingBox(tag, lookup(["show"], [tag]), undefined), { checked: true, fixed: false });
    assert.deepEqual(numberingBox(tag, lookup(["show"], [tag]), false), { checked: false, fixed: false });
    assert.deepEqual(numberingBox(tag, lookup(["show"], []), undefined), { checked: false, fixed: false });
    assert.deepEqual(numberingBox(tag, lookup(["show"], []), true), { checked: true, fixed: false });
    assert.deepEqual(numberingBox(tag, lookup([tag, "show"], []), false), { checked: true, fixed: true });
    assert.deepEqual(numberingBox(tag, undefined, undefined), { checked: false, fixed: false });
  }
  // Each switch reads only its own Tag.
  assert.deepEqual(numberingBox("anime", lookup(["daily", "show"], ["daily"]), undefined), {
    checked: false,
    fixed: false,
  });
});
