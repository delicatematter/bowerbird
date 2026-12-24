// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { READ_WAITS_MS, retryWait } from "../src/api.ts";

const answered = (status: number, type?: string) => ({ status, headers: new Headers(type ? { "content-type": type } : {}) });

test("a read with no answer, or a proxy's in its place, waits 12 s over three more tries, then stops", () => {
  for (const response of [undefined, answered(502), answered(503), answered(504), answered(404, "text/plain; charset=utf-8")]) {
    assert.deepEqual([1, 2, 3, 4].map((tries) => retryWait("title_list", tries, response)), [...READ_WAITS_MS, undefined]);
  }
  assert.equal(READ_WAITS_MS.reduce((sum, ms) => sum + ms, 0), 12_000);
});

test("a write or another failure is not tried again", () => {
  assert.equal(retryWait("title_create", 1, answered(503)), undefined);
  assert.equal(retryWait("title_create", 1), undefined);
  for (const status of [200, 401, 404, 500, 503]) assert.equal(retryWait("title_list", 1, answered(status, "application/json")), undefined);
});
