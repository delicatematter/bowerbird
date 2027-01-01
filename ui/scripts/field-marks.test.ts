// pnpm check
// A key a save restarts for says Restarts beside it, with settings_get's reason behind its mark.
import assert from "node:assert/strict";
import { test } from "node:test";
import { restartsMark } from "../src/field-marks.ts";
import type { Field } from "../src/types.ts";

const field = (key: string, more: Partial<Field> = {}): Field =>
  ({ key, shape: "text", fields: [], restarts: null, ...more }) as Field;

test("a key under a marked group does not repeat its group's mark", () => {
  const group = field("tmdb.rate_limit", { shape: "group", restarts: "Read once at start" });
  const inside = field("tmdb.rate_limit.at_once", { restarts: "Read once at start" });
  assert.equal(restartsMark(inside, group), undefined);
  assert.equal(restartsMark(inside, field("tmdb.other", { shape: "group" }))?.why, "Read once at start");
});
