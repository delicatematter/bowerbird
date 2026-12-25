// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { platesOf } from "../src/plate-colors.ts";

type Color = [number, number, number];

/** RGBA pixels: each color, and how many pixels have it. */
const pixels = (...colors: [Color, number][]) => colors.flatMap(([color, n]) => Array.from({ length: n }, () => [...color, 255]).flat());

const channels = (hex: string) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));

test("a colorless poster gets gray plates", () => {
  const plates = platesOf(pixels([[0, 0, 0], 10], [[90, 90, 90], 30], [[255, 255, 255], 20]));
  for (const color of [plates.back, plates.middle, plates.panel]) {
    const [r, g, b] = channels(color);
    assert.ok(r === g && g === b, color);
  }
});

test("a dull ground does not wash out a strong color of its hue", () => {
  // Three quarters dull blue: with every pixel equal the strong blue would count a quarter.
  const spread = (hex: string) => Math.max(...channels(hex)) - Math.min(...channels(hex));
  const { middle } = platesOf(pixels([[116, 120, 134], 75], [[40, 60, 200], 25]));
  assert.ok(spread(middle) > 0.9 * spread(platesOf(pixels([[40, 60, 200], 1])).middle), middle);
});

test("a near-black ground counts less than the poster's own color", () => {
  // Four fifths a near-black red, one fifth a dull blue: the blue is the hue.
  const [r, , b] = channels(platesOf(pixels([[0x14, 0x03, 0x03], 80], [[0x3a, 0x4a, 0x6a], 20])).middle);
  assert.ok(b > r, `${r} ${b}`);
});

test("a poster of two strong colors gets the larger one, not their gray average", () => {
  const orange: Color = [230, 120, 40];
  const plates = platesOf(pixels([orange, 60], [[40, 110, 200], 40]));
  assert.deepEqual(plates, platesOf(pixels([orange, 1])));
});

test("the back plate is darkest, then the panel, then the middle plate", () => {
  const { back, middle, panel } = platesOf(pixels([[200, 40, 40], 1]));
  const sum = (hex: string) => channels(hex).reduce((s, c) => s + c, 0);
  assert.ok(sum(back) < sum(panel) && sum(panel) < sum(middle), `${back} ${panel} ${middle}`);
});
