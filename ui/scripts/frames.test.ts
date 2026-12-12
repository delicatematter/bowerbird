// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { MAX_FRAMES, countedFrames } from "../src/frames.ts";

test("a season pack lights a frame per Part it fetches", () => {
  assert.deepEqual(countedFrames(5, 1, 3, "wanted"), ["held", "fetching", "fetching", "fetching", "wanted"]);
});

test("one frame per episode up to the cap, none past it", () => {
  assert.equal(countedFrames(MAX_FRAMES, 3, 0, "empty")?.length, MAX_FRAMES);
  assert.equal(countedFrames(MAX_FRAMES + 1, 3, 0, "empty"), undefined);
});
