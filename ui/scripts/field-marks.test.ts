// pnpm check
// A key a save restarts for says Restarts beside it, with settings_get's reason behind its mark.
import assert from "node:assert/strict";
import { test } from "node:test";
import { marks, originMark } from "../src/field-marks.ts";
import type { Field } from "../src/types.ts";

const field = (key: string, more: Partial<Field> = {}): Field =>
  ({ key, shape: "text", fields: [], pinned: null, restarts: null, ...more }) as Field;

test("a key under a marked group does not repeat its group's mark", () => {
  const group = field("tmdb.rate_limit", { shape: "group", restarts: "Read once at start" });
  const inside = field("tmdb.rate_limit.at_once", { restarts: "Read once at start" });
  assert.equal(marks(inside, group).restarts, undefined);
  assert.equal(marks(inside, field("tmdb.other", { shape: "group" })).restarts, "Read once at start");
});

// A key read from a file says so in its `?`; a default says nothing.
test("a field's origin mark", () => {
  assert.equal(originMark(false, null), undefined);
  assert.deepEqual(originMark(false, "file /config/settings.yaml"), { origin: "File", why: "/config/settings.yaml" });
  assert.equal(originMark(true, "file /config/settings.yaml"), undefined, "an edit no longer reads from the file");
});
