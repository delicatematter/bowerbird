// pnpm check
// BEHAVIORS.md 3.7: a run that had to wait says until when, in local time.
import assert from "node:assert/strict";
import { test } from "node:test";
import { runWords, waitingUntilLabel } from "../src/words.ts";

test("a waiting run's time is read from what the server wrote; any other outcome is left as it is", () => {
  const until = "2027-01-01T01:00:00Z";
  const now = Date.parse("2027-01-01T00:20:00Z");
  assert.equal(runWords(`waiting until ${until}`, now), waitingUntilLabel(until, now));
  assert.equal(runWords("2 downloads canceled", now), "2 downloads canceled");
});
