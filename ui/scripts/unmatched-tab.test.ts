// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { unmatchedAddress, unmatchedWords } from "../src/unmatched-tab.ts";

test("the head counts only what is there", () => {
  assert.deepEqual(unmatchedWords({ files: 7, picks: 1, notFound: 0 }), ["1 to pick", "7 not recognised"]);
  assert.deepEqual(unmatchedWords({ files: 0, picks: 0, notFound: 0 }), []);
});

test("the tab's address keeps its bare key first", () => {
  assert.equal(unmatchedAddress(new URLSearchParams("")), "/?unmatched");
  assert.equal(unmatchedAddress(new URLSearchParams("unmatched=&place=movies&files=2")), "/?unmatched&place=movies&files=2");
});
