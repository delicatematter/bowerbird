// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { previewRows } from "../src/preview.ts";
import { numbersIn } from "./numbers-in.ts";

const file = { name: "A", bytes: 1, score: 1 };
const replacement = { title_id: "t", title: "A", parts: null, held: file, release: file, searched_at: "2026-12-01T00:00:00Z" };

test("a plan reads as estimates, the Titles never searched apart, and an empty one has no rows", () => {
  const said = (plan: Parameters<typeof previewRows>[0]) => previewRows(plan).map(({ key, figure }) => [key, ...numbersIn(figure)]);
  assert.deepEqual(said({ searches: 263, replacements: [replacement], unknown: 12 }), [["searches", "263"], ["replacements", "1"], ["unknown", "12"]]);
  assert.deepEqual(said({ searches: 1 }), [["searches", "1"], ["replacements", "0"]]);
  assert.deepEqual(said({ ruled_out: 2 }), [["ruled_out", "2"]]);
  assert.deepEqual(said({}), []);
});
