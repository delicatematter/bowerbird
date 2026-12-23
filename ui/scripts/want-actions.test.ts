// Search now on a Title's page: `node scripts/run.ts scripts/want-actions.test.ts`.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { DatedPart, WantState } from "../src/types.ts";
import { searchNow } from "../src/want-actions.ts";

test("Search now is off only while a film is searched, not while a Feed's Release waits", () => {
  const want = (state: WantState, matched = true) => ({ matched, state });
  const part = (state: DatedPart["state"], choosing = false) => ({ id: "part_1", state, choosing });
  assert.equal(searchNow(want("searching"), true, [part("searching")], []), "off");
  assert.equal(searchNow(want("choosing"), true, [part("searching", true)], []), "on", "asking ends the wait");
  assert.equal(searchNow(want("missing"), true, [part("missing")], []), "on");
  assert.equal(searchNow(want("searching"), false, [part("searching")], []), undefined);
  assert.equal(searchNow(want("missing", false), true, [part("missing")], []), undefined);
  assert.equal(searchNow(null, true, [part("available")], ["part_1"]), "on");
  assert.equal(searchNow(null, true, [part("available")], []), undefined);
});
