// Draws the poster of each Title in posters.json that has none in posters/. To draw one again, delete its picture first.
//   node docs/demo/draw.mjs
// Needs Chrome, and macOS for its fonts.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { posterSvg } from "./art.mjs";
import { openChrome } from "./chrome.mjs";
import { POSTERS, TITLES, posterFile } from "./library.mjs";

const recipes = JSON.parse(readFileSync(join(import.meta.dirname, "posters.json"), "utf8"));
mkdirSync(POSTERS, { recursive: true });
const chrome = await openChrome();
try {
  // 800 x 1,200.
  const page = await chrome.page({ width: 600, height: 900, scale: 4 / 3 });
  for (const title of TITLES) {
    const file = join(POSTERS, posterFile(title));
    if (existsSync(file)) continue;
    if (!recipes[title.name]) throw new Error(`posters.json has nothing for ${title.name}`);
    await page.go(`data:text/html;base64,${Buffer.from(`<!doctype html><meta charset="utf-8"><style>body{margin:0}svg{display:block}</style>${posterSvg(title.name, recipes[title.name])}`).toString("base64")}`);
    writeFileSync(file, await page.shot("webp", undefined, 88));
    console.log(file);
  }
} finally {
  await chrome.close();
}
