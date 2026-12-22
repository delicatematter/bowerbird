// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { against, averageOf, heldSizes, levelOf, placedOn, rowScale, scaleTo, sizesAt } from "../src/size-scale.ts";
import type { LevelSummary, TitleFile } from "../src/types.ts";

const G = 1e9;
const web: LevelSummary = {
  resolution: "2160p",
  two_hours: { min: "8GB", max: "90GB", target: "20GB", on_target_min: "16GB", on_target_max: "24GB" },
};
const open: LevelSummary = { resolution: "1080p", two_hours: { min: null, max: null, target: null, on_target_min: null, on_target_max: null } };
const file = (more: Partial<TitleFile>) => ({ part_id: "a", bytes: 3 * G, running_seconds: 3600, level: 1, piece: null, ...more }) as TitleFile;

test("a Level's sizes for a running time, by the hour", () => {
  assert.deepEqual(sizesAt(web, 3600), { min: 4 * G, max: 45 * G, target: 10 * G, onTarget: { from: 8 * G, to: 12 * G } });
  assert.deepEqual(sizesAt(open, 3600), { min: null, max: null, target: null, onTarget: null });
});

test("the track runs a little past the largest size on it", () => {
  const sizes = sizesAt(web, 7200);
  assert.equal(scaleTo([sizes], [50 * G]), 90 * G * 1.12);
  assert.equal(scaleTo([sizes], [100 * G]), 100 * G * 1.12, "a file past the range");
  const placed = placedOn(100 * G, sizes, 73 * G);
  assert.deepEqual(placed, { range: { from: 8, to: 90 }, target: { from: 16, to: 24 }, at: 73 });
  assert.equal(placedOn(100 * G, sizes).at, null, "no file, no dot");
  assert.deepEqual(placedOn(100 * G, sizesAt(open, 7200), 50 * G), { range: { from: 0, to: 100 }, target: null, at: 50 });
});

test("the Level is the one the file meets, else the first", () => {
  assert.equal(levelOf([web, open], file({ level: 2 })), open);
  assert.equal(levelOf([web, open], file({ level: null })), web);
  assert.equal(levelOf([], undefined), undefined);
});

test("pieces add up, a second copy does not, and an unread running time is left out", () => {
  const held = heldSizes([
    file({ part_id: "cd", piece: 1 }),
    file({ part_id: "cd", piece: 2, bytes: G }),
    file({ part_id: "twice" }),
    file({ part_id: "twice", bytes: 9 * G }),
    file({ part_id: "unread", running_seconds: null }),
  ]);
  assert.deepEqual(held, [
    { bytes: 4 * G, seconds: 7200, level: 1 },
    { bytes: 3 * G, seconds: 3600, level: 1 },
  ]);
});

test("a show's average episode takes the Level most files meet", () => {
  const one = (bytes: number, level: number | null) => ({ bytes, seconds: 1800, level });
  assert.deepEqual(averageOf([one(2 * G, 2), one(4 * G, 1), one(3 * G, 1)]), { bytes: 3 * G, seconds: 1800, level: 1 });
  assert.equal(averageOf([]), undefined);
});

test("a season table's sliders share one scale, set by its largest file", () => {
  const sizes = { min: 1 * G, max: 7 * G, target: 2 * G, onTarget: { from: 1.8 * G, to: 2.2 * G } };
  assert.equal(rowScale(sizes, 4 * G), 5.4 * G);
  assert.equal(rowScale(sizes, 1 * G), 2.7 * G);
});

test("a file is over, under or on its target", () => {
  const sizes = { min: 1 * G, max: 7 * G, target: 2 * G, onTarget: { from: 1.8 * G, to: 2.2 * G } };
  assert.deepEqual([3, 1.5, 2].map((size) => against(sizes, size * G)), ["over", "under", "on"]);
  assert.equal(against({ ...sizes, target: null, onTarget: null }, 3 * G), "on");
});
