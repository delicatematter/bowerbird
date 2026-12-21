// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { platesOf } from "../src/plate-colors.ts";

/** RGBA pixels, `w` x `h`, from a color per pixel. */
function image(w: number, h: number, color: (x: number, y: number) => [number, number, number]): number[] {
  const rgba: number[] = [];
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) rgba.push(...color(x, y), 255);
  return rgba;
}

test("the plates match Pillow's resize and median cut, as the mock was drawn", () => {
  // Expected values from Pillow 13 running the mock's script on the same pixels.
  const gradient = image(120, 180, (x, y) => [(x * 7) % 256, (y * 3) % 256, (x * y) % 256]);
  assert.deepEqual(platesOf(gradient, 120, 180), { back: "#012711", middle: "#0a4323" });
});

test("a colorless poster gets gray plates", () => {
  const plates = platesOf(image(60, 90, (x) => [x * 4, x * 4, x * 4]), 60, 90);
  for (const color of [plates.back, plates.middle]) {
    assert.equal(color.slice(1, 3), color.slice(3, 5), color);
    assert.equal(color.slice(3, 5), color.slice(5, 7), color);
  }
});

test("a near-black ground counts less than the poster's own color", () => {
  // Four fifths a near-black red, one fifth a dull blue: the blue is the hue.
  const plates = platesOf(image(40, 60, (_, y) => (y < 48 ? [0x14, 0x03, 0x03] : [0x3a, 0x4a, 0x6a])), 40, 60);
  assert.deepEqual(plates, { back: "#151f33", middle: "#2b3852" });
});

test("the back plate is darker than the middle one", () => {
  const plates = platesOf(image(60, 90, () => [200, 40, 40]), 60, 90);
  const sum = (hex: string) => [1, 3, 5].reduce((s, at) => s + parseInt(hex.slice(at, at + 2), 16), 0);
  assert.ok(sum(plates.back) < sum(plates.middle), JSON.stringify(plates));
});
