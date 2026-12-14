// node --test scripts/
// #1147: the two seeding limits show only while downloads are kept.
import assert from "node:assert/strict";
import { test } from "node:test";
import { shownNow } from "../src/shown-when.ts";
import type { Field } from "../src/types.ts";

const field = (key: string, rest: Partial<Field> = {}) => ({ key, fields: [], default: null, ...rest }) as unknown as Field;
const sections = [
  field("downloads", {
    fields: [
      field("downloads.after_placing", { default: "keep" }),
      field("downloads.remove_at_ratio"),
      field("downloads.remove_after_days"),
    ],
  }),
];

const LIMITS = ["downloads.remove_at_ratio", "downloads.remove_after_days"];

/** A Settings page's draft over saved values, as `Values` reads it. */
function page(saved: Record<string, unknown>) {
  const draft: Record<string, unknown> = {};
  const read = (key: string) => (key in draft ? draft[key] : saved[key]);
  return {
    type: (key: string, value: unknown) => (draft[key] = value),
    shown: () => LIMITS.filter((key) => shownNow(key, read, sections)),
  };
}

test("Remove hides both limits, Keep shows them", () => {
  const p = page({ "downloads.after_placing": "keep" });
  assert.deepEqual(p.shown(), LIMITS);
  p.type("downloads.after_placing", "remove");
  assert.deepEqual(p.shown(), []);
  p.type("downloads.after_placing", "keep");
  assert.deepEqual(p.shown(), LIMITS);
});

test("a stored Remove hides them; unset shows them", () => {
  const p = page({ "downloads.after_placing": "remove" });
  assert.deepEqual(p.shown(), []);
  p.type("downloads.after_placing", undefined);
  assert.deepEqual(p.shown(), LIMITS);
});
