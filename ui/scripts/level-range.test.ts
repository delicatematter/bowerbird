// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { levelRange, placeOn, sizesFor, trackOf } from "../src/level-range.ts";
import type { Level } from "../src/types.ts";

const level = (more: Partial<Level>): Level => ({ resolution: "1080p", ...more });
const G = 1e9;

test("a level's ends: a missing one follows its target, and a target past the largest aims at the largest", () => {
  assert.deepEqual(levelRange(level({ min: "4GB/h", target: "10GB/h", max: "45GB/h" }), 20), { min: 4 * G, aim: 10 * G, max: 45 * G, tolerance: 2 * G });
  assert.deepEqual(levelRange(level({ target: "8GB/h" }), 25), { min: 4 * G, aim: 8 * G, max: 16 * G, tolerance: 2 * G });
  assert.deepEqual(levelRange(level({ min: "0B/h", max: "200GB/h" }), 20), { min: 0, aim: 200 * G, max: 200 * G, tolerance: 0 });
  assert.deepEqual(levelRange(level({}), 20), { min: null, aim: null, max: null, tolerance: 0 });
});

test("a level's track: one scale for every level, clamped, the tolerance kept inside the bar", () => {
  assert.deepEqual([0, 0.5, 5, 50, 200].map((size) => Math.round(placeOn(size * G))), [0, 0, 50, 100, 100]);
  const track = trackOf(levelRange(level({ min: "0.5GB/h", target: "5GB/h", max: "5.5GB/h" }), 20));
  assert.equal(track.bar.from, 0);
  assert.equal(track.tolerance?.to, track.bar.to, "6 GB/h is past the largest");
  assert.equal(Math.round(track.tick ?? 0), 50);
  assert.deepEqual(trackOf(levelRange(level({ min: "0B/h", max: "200GB/h" }), 20)), { bar: { from: 0, to: 100 }, tolerance: null, tick: 100 });
  assert.deepEqual(trackOf(levelRange(level({}), 20)), { bar: { from: 0, to: 100 }, tolerance: null, tick: null });
});

test("a file's sizes at a level, by its length", () => {
  const range = levelRange(level({ min: "4GB/h", target: "10GB/h", max: "45GB/h" }), 20);
  assert.deepEqual(sizesFor(range, 30), { min: 2 * G, aim: 5 * G, max: 22.5 * G });
  assert.deepEqual(sizesFor(range, 90), { min: 6 * G, aim: 15 * G, max: 67.5 * G });
  assert.deepEqual(sizesFor(levelRange(level({}), 20), 90), { min: null, aim: null, max: null });
});
