// node --test scripts/
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { MAX_FRAMES, countedFrames } from "../src/frames.ts";

test("a season pack lights a frame per Part it fetches", () => {
  assert.deepEqual(countedFrames(5, 1, 3, "wanted"), ["held", "fetching", "fetching", "fetching", "wanted"]);
});

test("one frame per episode up to the cap, none past it", () => {
  assert.equal(countedFrames(MAX_FRAMES, 3, 0, "empty")?.length, MAX_FRAMES);
  assert.equal(countedFrames(MAX_FRAMES + 1, 3, 0, "empty"), undefined);
});

// #1888: read from style.css as the browser cascades it: a frame's own rule, else the strip's. The
// @container rules, where the numbers hide, are left out.
test("each strip number meets 4.5:1 against its frame", () => {
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/@container[^{]*\{(?:[^{}]*\{[^{}]*\})*[^{}]*\}/g, "");
  const vars = new Map([...css.matchAll(/(--[\w-]+):\s*(#[0-9a-f]{3,6})\s*;/g)].map(([, name, hex]) => [name, hex]));
  const rules = new Map<string, string>();
  for (const [, selectors, body] of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    for (const selector of selectors.split(",")) rules.set(selector.trim(), (rules.get(selector.trim()) ?? "") + body);
  }
  const declared = (selector: string, property: string) =>
    new RegExp(`(?:^|[;\\s])${property}:\\s*([^;]+);`).exec(rules.get(selector) ?? "")?.[1].trim();
  const hexes = (value: string) =>
    [...value.replace(/var\((--[\w-]+)\)/g, (_, name) => vars.get(name) ?? name).matchAll(/#[0-9a-f]{6}\b|#[0-9a-f]{3}\b/g)].map(
      ([hex]) => hex,
    );
  const luminance = (hex: string) => {
    const full = hex.length === 4 ? `#${[...hex.slice(1)].map((c) => c + c).join("")}` : hex;
    const [r, g, b] = [1, 3, 5]
      .map((at) => parseInt(full.slice(at, at + 2), 16) / 255)
      .map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const contrast = (a: string, b: string) => {
    const [high, low] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return (high + 0.05) / (low + 0.05);
  };
  const strip = hexes(declared(".strip", "background") ?? "");
  for (const frame of ["held", "fetching", "wanted", "upcoming", "off"]) {
    const color = hexes(declared(`.strip .frames .frame-${frame}`, "color") ?? declared(".strip .frames i", "color") ?? "");
    const ground = [`.strip .frames .frame-${frame}`, `.frame-${frame}`]
      .map((selector) => declared(selector, "background"))
      .find((value) => value !== undefined);
    const grounds = ground ? hexes(ground) : strip;
    assert.equal(color.length, 1, frame);
    assert.ok(grounds.length > 0, frame);
    for (const under of grounds) {
      const ratio = contrast(color[0], under);
      assert.ok(ratio >= 4.5, `${frame}: ${color[0]} on ${under} is ${ratio.toFixed(2)}:1`);
    }
  }
});
