// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { cancelOff } from "../src/cancel-off.ts";

test("Cancel is off until something changed, and while its save is on the way", () => {
  assert.equal(cancelOff(true, "rest"), true);
  assert.equal(cancelOff(false, "rest"), false);
  assert.equal(cancelOff(false, "checking"), true);
  assert.equal(cancelOff(false, "running"), true);
});
