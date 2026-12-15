// node --test scripts/
// The tab's pure helpers; unmatched-page.test.ts draws and clicks the tab itself.
import assert from "node:assert/strict";
import { test } from "node:test";
import { unmatchedAddress } from "../src/unmatched-tab.ts";
import { unmatchedWords } from "../src/words.ts";

test("the head counts only what is there", () => {
  assert.deepEqual(unmatchedWords({ files: 7, picks: 1, notFound: 0 }), ["1 to match", "7 not recognized"]);
  assert.deepEqual(unmatchedWords({ files: 0, picks: 0, notFound: 0 }), []);
});

test("the tab's address keeps its bare key first", () => {
  assert.equal(unmatchedAddress(new URLSearchParams("")), "/?unmatched");
  assert.equal(unmatchedAddress(new URLSearchParams("unmatched=&place=movies&files=2")), "/?unmatched&place=movies&files=2");
});
