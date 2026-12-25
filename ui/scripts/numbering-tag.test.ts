// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Known } from "../src/types.ts";
import { numberingBox } from "../src/numbering-tag.ts";

const lookup = (tags: string[], known = false) => ({ tags, known: known ? ({} as Known) : null });

test("a Numbering Tag's switch starts as the Title's Tags say, follows the person, and stays on once the Title is in the Library", () => {
  for (const tag of ["daily", "anime"]) {
    assert.deepEqual(numberingBox(tag, lookup(["show", tag]), undefined), { checked: true, fixed: false, given: true });
    assert.deepEqual(numberingBox(tag, lookup(["show", tag]), false), { checked: false, fixed: false, given: true });
    assert.deepEqual(numberingBox(tag, lookup(["show"]), undefined), { checked: false, fixed: false, given: false });
    assert.deepEqual(numberingBox(tag, lookup(["show"]), true), { checked: true, fixed: false, given: false });
    assert.deepEqual(numberingBox(tag, lookup([tag, "show"], true), false), { checked: true, fixed: true, given: true });
    assert.deepEqual(numberingBox(tag, undefined, undefined), { checked: false, fixed: false, given: false });
  }
  // Each switch reads only its own Tag.
  assert.deepEqual(numberingBox("anime", lookup(["daily", "show"]), undefined), {
    checked: false,
    fixed: false,
    given: false,
  });
});
