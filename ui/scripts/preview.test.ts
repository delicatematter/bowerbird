// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { previewRows } from "../src/preview.ts";

const file = { name: "A", bytes: 1, score: 1 };
const replacement = { title_id: "t", title: "A", parts: null, held: file, release: file, searched_at: "2026-12-01T00:00:00Z" };

test("a plan reads as estimates, the Titles never searched apart, and an empty one has no rows", () => {
  const said = (plan: Parameters<typeof previewRows>[0]) => previewRows(plan).map(({ head, figure }) => `${head} ${figure}`);
  assert.deepEqual(said({ searches: 263, replacements: [replacement], unknown: 12 }), ["Searches about 263", "Replacements about 1", "Never searched, not in this estimate 12 Titles"]);
  assert.deepEqual(said({ searches: 1 }), ["Searches about 1", "Replacements about 0"]);
  assert.deepEqual(said({ ruled_out: 2 }), ["Ruled out 2 downloads"]);
  assert.deepEqual(said({}), []);
});
