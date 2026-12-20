// pnpm test
// #2971: the tab icon is the film B. Every icon link in the page head names a file that is built into the served
// files, and the old mark is gone.
// Mutations: pointing the SVG link at a missing name fails the link test; deleting ui/public/favicon.ico fails it too.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";

const UI = new URL("..", import.meta.url);
const head = readFileSync(new URL("index.html", UI), "utf8");
const links = [...head.matchAll(/<link rel="(icon|apple-touch-icon)"[^>]*href="([^"]+)"/g)].map((m) => m[2]);

test("the head links the new icon in SVG, PNG, ICO and touch sizes, each a file the build serves", () => {
  assert.deepEqual(links, ["/bowerbird-icon.svg", "/icon-32.png", "/favicon.ico", "/apple-touch-icon.png"]);
  for (const href of links) {
    assert.ok(existsSync(new URL(`public${href}`, UI)), `${href} is in ui/public`);
    // A built page also holds the file at the site root, which is where the binary serves it from.
    if (existsSync(new URL("dist/index.html", UI))) assert.ok(existsSync(new URL(`dist${href}`, UI)), `${href} is in the build`);
  }
});

test("the raster files are what their names say", () => {
  const png = (name: string) => readFileSync(new URL(`public/${name}`, UI));
  const size = (name: string) => [png(name).readUInt32BE(16), png(name).readUInt32BE(20)];
  assert.deepEqual(size("icon-32.png"), [32, 32]);
  assert.deepEqual(size("apple-touch-icon.png"), [180, 180]);
  assert.deepEqual([...readFileSync(new URL("public/favicon.ico", UI)).subarray(0, 4)], [0, 0, 1, 0]);
});

test("the old mark is gone", () => {
  assert.ok(!existsSync(new URL("../assets/brand/logo.svg", UI)));
  assert.ok(!head.includes("logo.svg"));
});
