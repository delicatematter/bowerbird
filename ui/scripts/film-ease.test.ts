import assert from "node:assert/strict";
import { test } from "node:test";
import { eased } from "../src/film-ease.ts";

test("a film drawing moves steadily to what is done, never past it, and gets there", () => {
  const frame = 1 / 60;
  const cases: [string, number, number][] = [
    ["from start to end", 0, 1],
    ["one report to the next", 0.4, 0.45],
  ];
  for (const [name, from, goal] of cases) {
    let shown = from;
    let frames = 0;
    while (shown < goal) {
      const next = eased(shown, goal, frame);
      assert.ok(next > shown && next <= goal, `${name}: ${shown} to ${next}`);
      assert.ok(next - shown < 0.1, `${name}: a jump from ${shown} to ${next}`);
      shown = next;
      assert.ok(++frames < 60 * 2, `${name}: still at ${shown} after two seconds`);
    }
  }
  assert.equal(eased(0.9, 0.1, frame), 0.1, "a new scan starts over at once");
});
