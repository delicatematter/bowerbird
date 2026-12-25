// What a metrics Token's lifetime takes. Run by `pnpm check` with Node's test runner.
import assert from "node:assert/strict";
import { test } from "node:test";
import { lifetimeProblem } from "../src/words.ts";

test("an empty lifetime is taken, for a Token that never ends; a zero or unreadable one is refused", () => {
  assert.equal(lifetimeProblem(undefined), undefined);
  assert.equal(lifetimeProblem("30d"), undefined);
  assert.notEqual(lifetimeProblem("0d"), undefined);
  assert.notEqual(lifetimeProblem("soon"), undefined);
});
