// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { dailyBox } from "../src/daily-tag.ts";

const lookup = (tags: string[], suggested_tags: string[]) => ({ tags, suggested_tags });

test("the daily box starts as title_lookup suggests, follows the person, and stays on once the Title has it", () => {
  assert.deepEqual(dailyBox(lookup(["show"], ["daily"]), undefined), { checked: true, fixed: false });
  assert.deepEqual(dailyBox(lookup(["show"], ["daily"]), false), { checked: false, fixed: false });
  assert.deepEqual(dailyBox(lookup(["show"], []), undefined), { checked: false, fixed: false });
  assert.deepEqual(dailyBox(lookup(["show"], []), true), { checked: true, fixed: false });
  assert.deepEqual(dailyBox(lookup(["daily", "show"], []), false), { checked: true, fixed: true });
  assert.deepEqual(dailyBox(undefined, undefined), { checked: false, fixed: false });
});
