// design-check: the rules of docs/design-language.md that the source files prove.
import assert from "node:assert/strict";
import { globSync, readFileSync } from "node:fs";
import { test } from "node:test";

/** Rule 42: each top-level name homed on two pages, with the reason a person using them would give. */
const SPLITS: Record<string, string> = {
  auth: "The DNS name and Let's Encrypt (auth.public_url, auth.lets_encrypt) are the server's address, so they sit under Advanced (#2681).",
};

function splitNames(homes: Record<string, { settings: string[] }>): Record<string, string[]> {
  const pages = new Map<string, Set<string>>();
  for (const [page, home] of Object.entries(homes)) {
    for (const prefix of home.settings) {
      const name = prefix.split(".")[0];
      pages.set(name, (pages.get(name) ?? new Set()).add(page));
    }
  }
  return Object.fromEntries([...pages].filter(([, on]) => on.size > 1).map(([name, on]) => [name, [...on].sort()]));
}

test("design-check: rule 42, the settings of one top-level name sit on one page unless SPLITS gives the reason", () => {
  assert.deepEqual(splitNames({ metadata: { settings: ["tmdb"] }, advanced: { settings: ["tmdb.rate_limit", "serve"] } }), { tmdb: ["advanced", "metadata"] });
  const homes = JSON.parse(readFileSync(new URL("../src/settings-homes.json", import.meta.url), "utf8")) as Record<string, { settings: string[] }>;
  assert.deepEqual(Object.keys(splitNames(homes)).sort(), Object.keys(SPLITS).sort(), "docs/design-language.md rule 42");
});

/** Tokens: a new look is a new token in style.css's theme block, or it is an existing token. */
const TOKEN_EXCEPTIONS: { file: string; pattern: RegExp; reason: string }[] = [];

/** The theme block's text, and the lines of the rest with their numbers. */
function cssOutsideTheme(css: string): { theme: string; lines: [number, string][] } {
  const start = css.indexOf(":root {");
  const end = css.indexOf("\n}\n", start) + 3;
  const theme = css.slice(start, end);
  const blank = css.slice(0, start) + theme.replace(/[^\n]/g, " ") + css.slice(end);
  const stripped = blank.replace(/\/\*[\s\S]*?\*\//g, (comment) => comment.replace(/[^\n]/g, " "));
  return { theme, lines: stripped.split("\n").map((line, index): [number, string] => [index + 1, line]) };
}

const RAW_COLOR = /#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(|(?<![\w-])(?:white|black|red|green|blue|gray|grey|silver|beige)(?![\w-])/;

/** Beige (`--selected`, `--beam`) fills a selected row, button or menu item; text over it may mix in `--selected-ink`. */
const BEIGE_TEXT = /^(color|-webkit-text-fill-color|caret-color|text-decoration|text-decoration-color|text-shadow)$/;

function cssViolations(css: string): string[] {
  const found: string[] = [];
  for (const [n, line] of cssOutsideTheme(css).lines) {
    const declaration = /^\s*([\w-]+)\s*:\s*(.*)$/.exec(line);
    if (RAW_COLOR.test(line) && !/^\s*@|url\(/.test(line)) found.push(`${n}: color: ${line.trim()}`);
    if (!declaration) continue;
    const [, property, value] = declaration;
    if ((property === "font-size" && /\d(px|rem|em)\b/.test(value) && !value.includes("var(")) || (property === "font" && /\b\d+(\.\d+)?(px|rem)\b(?!\))/.test(value.split("/")[0] ?? ""))) found.push(`${n}: font size: ${line.trim()}`);
    if (property === "border-radius" && !value.replace(/;\s*$/, "").trim().split(/\s+/).every((part) => part === "0" || /^var\(--radius[\w-]*\)$/.test(part))) found.push(`${n}: radius: ${line.trim()}`);
    if (BEIGE_TEXT.test(property) && /var\(--(selected|beam)\)/.test(value) && !value.includes("var(--selected-ink)")) found.push(`${n}: beige text: ${line.trim()}`);
    if (property === "z-index" && !/^(0|var\(--layer-[\w-]+\)|calc\(var\(--layer-[\w-]+\) [+-] \d\))\s*;?$/.test(value.trim())) found.push(`${n}: z-index: ${line.trim()}`);
  }
  return found;
}

/** A `style={{ … }}` that sets a color, or a literal size, in a component. */
function inlineViolations(source: string): string[] {
  const found: string[] = [];
  for (const match of source.matchAll(/style=\{\{([^}]*)\}\}/g)) {
    const body = match[1];
    const n = source.slice(0, match.index).split("\n").length;
    if (/\b(color|background\w*|border\w*|fill|stroke|font\w*|padding\w*|margin\w*|gap)\s*:/.test(body) || /:\s*("|')?-?\d+(\.\d+)?(px|rem|em)?\1\s*(,|$)/.test(body)) found.push(`${n}: ${match[0]}`);
  }
  return found;
}

/** Styles: text takes a type style and a tone (docs/design-language.md, Styles); only the Styles block sets face, size and tracking. */
const TONES = /^(var\(--(ink|dim|faint|error|pending|result|bad|attention|success|accent|selected-ink|recommended-ink)\)|inherit|transparent|currentColor|Canvas|CanvasText)( !important)?;$/;

function styleViolations(css: string): string[] {
  const found: string[] = [];
  const lines = cssOutsideTheme(css).lines;
  const raw = css.split("\n");
  const start = raw.findIndex((line) => line.startsWith("/* ---- Styles"));
  const end = raw.findIndex((line, index) => index > start && line.startsWith("/* ---- "));
  let depth = 0;
  let at = "";
  for (const [index, [n, line]] of lines.entries()) {
    if (depth === 0) at = /^@(media|container)/.test(line) ? "query" : /^@font-face/.test(line) ? "face" : "";
    depth += (line.match(/\{/g) ?? []).length - (line.match(/\}/g) ?? []).length;
    const declaration = /^\s*([\w-]+)\s*:\s*(.*)$/.exec(line);
    if (!declaration || at === "face" || (index > start && index < end)) continue;
    const [, property, value] = declaration;
    const v = value.trim();
    if (/^(font|font-family|letter-spacing)$/.test(property) && v !== "inherit;") found.push(`${n}: type: ${line.trim()}`);
    if (property === "font-size" && !/^(inherit|0);$/.test(v) && !(at === "query" && /^var\(--type-[\w-]+\);$/.test(v))) found.push(`${n}: type: ${line.trim()}`);
    if (property === "font-weight" && !/^(400|500|600|inherit);$/.test(v)) found.push(`${n}: weight: ${line.trim()}`);
    if (property === "color" && !TONES.test(v)) found.push(`${n}: tone: ${line.trim()}`);
  }
  return found;
}

const allowed = (file: string, line: string) => TOKEN_EXCEPTIONS.some((entry) => entry.file === file && entry.pattern.test(line));

test("design-check: tokens, the lint finds a raw color, size, radius, layer or beige text", () => {
  const css = ":root {\n  --a: #fff;\n}\n.x {\n  color: #fff;\n  background: rgb(0 0 0 / 0.5);\n  font-size: 13px;\n  border-radius: 3px;\n  z-index: 4;\n  color: var(--beam);\n}\n.y {\n  color: var(--a);\n  border-radius: var(--radius-s);\n  z-index: calc(var(--layer-raised) + 2);\n  background: var(--selected);\n  color: color-mix(in srgb, var(--selected-ink) 70%, var(--selected));\n}\n";
  assert.equal(cssViolations(css).length, 6);
  assert.deepEqual(inlineViolations(`<i style={{ left: pct(x) }} /><b style={{ color: "red" }} /><u style={{ width: 12 }} />`).length, 2);
});

test("design-check: tokens, style.css and every component use only theme tokens", () => {
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  const found = cssViolations(css).filter((line) => !allowed("style.css", line));
  for (const file of globSync("src/**/*.tsx", { cwd: new URL("..", import.meta.url) })) {
    const source = readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
    found.push(...inlineViolations(source).filter((line) => !allowed(file, line)).map((line) => `${file}:${line}`));
  }
  assert.deepEqual(found, [], "docs/design-language.md, Tokens");
});

test("design-check: styles, the lint finds a face, size, tracking, weight or tone of a rule's own", () => {
  const css = ":root {\n  --a: #fff;\n}\n/* ---- Styles */\n.type-x,\n.a {\n  font-family: var(--text);\n  font-size: var(--type-s);\n}\n/* ---- Controls */\n.b {\n  font-size: var(--type-s);\n  font: 500 var(--type-m) var(--text);\n  letter-spacing: 0.02em;\n  font-weight: 700;\n  color: var(--black);\n}\n.c {\n  font: inherit;\n  font-size: 0;\n  font-weight: 600;\n  color: var(--dim);\n}\n@media (max-width: 40rem) {\n  .d {\n    font-size: var(--type-s);\n  }\n}\n";
  assert.equal(styleViolations(css).length, 5);
});

test("design-check: styles, style.css takes every text look from the Styles block", () => {
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  assert.deepEqual(styleViolations(css), [], "docs/design-language.md, Styles");
});

test("design-check: tokens, the Organizer's ROW is --row-height-dense", () => {
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  const organizer = readFileSync(new URL("../src/pages/Organizer.tsx", import.meta.url), "utf8");
  assert.equal(`${/^const ROW = (\d+);/m.exec(organizer)?.[1]}px`, /--row-height-dense: (\d+px);/.exec(css)?.[1]);
});

test("design-check: tokens, every palette sets the same colors, and the theme block none of them", () => {
  const palettes = JSON.parse(readFileSync(new URL("../src/palettes.json", import.meta.url), "utf8")) as { name: string; tokens: Record<string, string> }[];
  const keys = Object.keys(palettes[0].tokens).sort();
  for (const palette of palettes) assert.deepEqual(Object.keys(palette.tokens).sort(), keys, palette.name);
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  const theme = new Set([...cssOutsideTheme(css).theme.matchAll(/--([\w-]+):/g)].map((match) => match[1]));
  assert.deepEqual(keys.filter((key) => theme.has(key)), []);
});
