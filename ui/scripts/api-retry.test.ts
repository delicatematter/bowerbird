// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { READ_WAITS_MS, retryWait } from "../src/api.ts";

test("a read with no answer or a 502 to 504 waits 12 s over three more tries, then stops", () => {
  for (const status of [undefined, 502, 503, 504]) {
    assert.deepEqual([1, 2, 3, 4].map((tries) => retryWait("title_list", tries, status)), [...READ_WAITS_MS, undefined]);
  }
  assert.equal(READ_WAITS_MS.reduce((sum, ms) => sum + ms, 0), 12_000);
});

test("a write or another failure is not tried again", () => {
  assert.equal(retryWait("want_add", 1, 503), undefined);
  assert.equal(retryWait("want_add", 1), undefined);
  for (const status of [200, 401, 404, 500]) assert.equal(retryWait("title_list", 1, status), undefined);
});
