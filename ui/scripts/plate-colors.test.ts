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
  for (const color of [plates.back, plates.middle]) {
    const [r, g, b] = channels(color);
    assert.ok(r === g && g === b, color);
  }
});

test("a gray ground does not wash out the poster's own color", () => {
  // Three quarters gray: with every pixel equal the blue would be a quarter as strong.
  const { middle } = platesOf(pixels([[128, 128, 128], 75], [[40, 60, 200], 25]));
  assert.equal(middle, platesOf(pixels([[40, 60, 200], 1])).middle);
});

test("a near-black ground counts less than the poster's own color", () => {
  // Four fifths a near-black red, one fifth a dull blue: the blue is the hue.
  const [r, , b] = channels(platesOf(pixels([[0x14, 0x03, 0x03], 80], [[0x3a, 0x4a, 0x6a], 20])).middle);
  assert.ok(b > r, `${r} ${b}`);
});

test("the back plate is darker than the middle one", () => {
  const { back, middle } = platesOf(pixels([[200, 40, 40], 1]));
  const sum = (hex: string) => channels(hex).reduce((s, c) => s + c, 0);
  assert.ok(sum(back) < sum(middle), `${back} ${middle}`);
});
