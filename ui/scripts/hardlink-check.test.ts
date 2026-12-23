// Setup's Next past the hardlink check: a save goes on by itself only when every Media path has an answer.
import assert from "node:assert/strict";
import { test } from "node:test";
import { hardlinkRefusals, hardlinksSettled } from "../src/hardlink-check.ts";
import type { HardlinkState } from "../src/types.ts";

const found = (...states: (HardlinkState | undefined)[]) =>
  Object.fromEntries(states.map((state, at) => [`path-${at}`, state ? { hardlink: { state, reason: state === "refused" ? "fix" : null } } : { failed: true }]));

for (const [name, checks, settled, held] of [
  ["all known", found("works", "not_needed"), true, false],
  ["one refused", found("works", "refused"), false, true],
  ["one not known", found("works", "not_checked"), false, false],
  ["one whose check failed", found("works", undefined), false, false],
] as const) {
  test(`${name}: goes on ${settled}, holds Next ${held}`, () => {
    assert.equal(hardlinksSettled(checks), settled);
    assert.equal(hardlinkRefusals(checks).length > 0, held);
  });
}

test("two causes give both fixes, once each", () => {
  const refused = (reason: string) => ({ hardlink: { state: "refused" as const, reason } });
  assert.deepEqual(hardlinkRefusals({ films: refused("a"), shows: refused("b"), kids: refused("a") }), ["a", "b"]);
});
