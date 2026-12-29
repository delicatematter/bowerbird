// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { foundCount } from "../src/found-count.ts";

test("a try's Found count is the releases its table lists, even past a choose step's smaller count", () => {
  assert.equal(foundCount(2, 1, 1), 2);
});

test("with the judged releases dropped, the choose step's count stands, then the searches' sightings", () => {
  assert.equal(foundCount(0, 3, 5), 3);
  assert.equal(foundCount(0, undefined, 5), 5);
  assert.equal(foundCount(0, 0, 0), 0);
});
