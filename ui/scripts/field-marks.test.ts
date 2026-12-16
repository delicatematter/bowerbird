// node --test scripts/
// #1309: a key a save restarts for says Restarts beside it, with settings_get's reason behind its mark.
import assert from "node:assert/strict";
import { test } from "node:test";
import { marks, originMark } from "../src/field-marks.ts";
import type { Field } from "../src/types.ts";

const field = (key: string, more: Partial<Field> = {}): Field =>
  ({ key, shape: "text", fields: [], locked: null, restarts: null, ...more }) as Field;

test("a key under a marked group does not repeat its group's mark", () => {
  const group = field("tmdb.rate_limit", { shape: "group", restarts: "Read once at start" });
  const inside = field("tmdb.rate_limit.burst", { restarts: "Read once at start" });
  assert.equal(marks(inside, group).restarts, undefined);
  assert.equal(marks(inside, field("tmdb.other", { shape: "group" })).restarts, "Read once at start");
});

// #2008: settings_get's Origin wins while unedited; an edit or a Config item reads its value.
test("a Field's Origin mark", () => {
  const span = field("retention.events", { shape: "span", default: "365d" });
  assert.deepEqual(originMark(span, "365d", false, null), { origin: "default" });
  assert.deepEqual(originMark(span, "300d", false, "file /state/settings.yaml"), { origin: "file", why: "/state/settings.yaml" });
  assert.equal(originMark(span, "300d", true, "file /state/settings.yaml"), undefined);
  assert.deepEqual(originMark(span, undefined, true, "file /state/settings.yaml"), { origin: "default" });
  assert.deepEqual(originMark(field("serve.listen", { locked: "Set by a flag" }), "x", false, "flag --listen"), { origin: "locked", why: "Set by a flag" });
  assert.deepEqual(originMark(span, null, false), { origin: "default" }, "null on a Field with a default follows it");
  assert.equal(originMark(field("priority", { shape: "integer", default: null }), undefined, false), undefined, "no default: the example shows");
});
